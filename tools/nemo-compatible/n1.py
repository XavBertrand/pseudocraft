#!/usr/bin/env python3
"""N1: run pinned upstream NeMo on the committed synthetic fixture only."""

import argparse
import base64
import contextlib
import errno
import fcntl
import hashlib
import http.client
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import importlib.metadata
import json
import os
from pathlib import Path
import socket
import struct
import subprocess
import sys
import threading
import time

NEMO = "9fbf71351c4a5b9c94334eb655e6c8f6f7579bc9"
GLINER = "fastino/gliner2-privacy-filter-PII-multi"
GLINER_REV = "59894c087cb2923b01f337d4ee72f6ff84d5bdd6"
QWEN = "6a1a2eb6d15622bf3c96857206351ba97e1af16c30d7a74ee38970e434e9407e"
QWEN_SIZE = 1117320736
LLAMA_SHA256 = "b2a258d5aa30eb78174382fce65f3b7eb7248b3f5e5a68458a96b948818978e8"
LOCAL = "127.0.0.1"
CONTEXT = 16384
OUTPUT = 2048
RESERVE = 32
TIMEOUT = 300
# Ports exist only inside our fresh Linux network namespace.
DETECTOR, QWEN_SERVER = 18081, 18082
FIXTURE = Path(__file__).resolve().parent / "fixtures/n1.json"
ROLE_ALIAS = "gpt-oss-120b"  # preserve upstream role selection, never provider routing
LLM_MODEL = "pseudocraft-qwen-n1"
MAX_HTTP = 8 * 1024 * 1024


def digest(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def canonical_json(obj):
    return json.dumps(obj, ensure_ascii=False, sort_keys=True, allow_nan=False)


def dump(path, obj):
    with path.open("x", encoding="utf-8") as file:
        file.write(canonical_json(obj) + "\n")


def net_devices():
    # /proc/net/dev reveals devices in this process's kernel namespace,
    # unlike /sys/class/net when procfs and sysfs mounts are inherited.
    with open("/proc/net/dev", encoding="ascii") as file:
        return sorted(line.split(":", 1)[0].strip() for line in file if ":" in line)


def isolated_network():
    devices = net_devices()
    if devices != ["lo"]:
        raise RuntimeError(f"Not an isolated loopback-only kernel namespace: {devices!r}")
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as control:
        args = struct.pack("16sH22x", b"lo", 0)
        name, flags = struct.unpack("16sH22x", fcntl.ioctl(control, 0x8913, args))
        fcntl.ioctl(control, 0x8914, struct.pack("16sH22x", name, flags | 1))
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as listener:
        listener.bind((LOCAL, 0))
        listener.listen()
        with socket.create_connection(listener.getsockname(), timeout=1):
            with listener.accept()[0]:
                pass
    probes = {}
    for family, address in [(socket.AF_INET, "198.51.100.1"), (socket.AF_INET6, "2001:db8::1")]:
        try:
            with socket.socket(family, socket.SOCK_STREAM) as outbound:
                outbound.settimeout(1)
                outbound.connect((address, 443))
        except OSError as exc:
            if exc.errno not in (errno.ENETUNREACH, errno.EHOSTUNREACH, errno.EAFNOSUPPORT):
                raise
            probes[address] = errno.errorcode[exc.errno]
        else:
            raise RuntimeError("External socket unexpectedly connected")
    return {"interfaces": devices, "loopback_tcp": True, "outbound_tcp": probes}


def configure_env(working):
    # No inherited proxy, remote keys or telemetry environment. HOME is a
    # fresh directory; hold the provisioned HF cache explicitly instead.
    before = os.environ.copy()
    cache = before.get("HF_HUB_CACHE")
    if not cache or not Path(cache).is_absolute():
        raise ValueError("Set HF_HUB_CACHE to the absolute provisioned asset-dir/hf directory")
    os.environ.clear()
    os.environ.update({
        "PATH": before.get("PATH", os.defpath),
        "HOME": str(working), "HF_HUB_CACHE": cache,
        "HF_HUB_OFFLINE": "1", "TRANSFORMERS_OFFLINE": "1",
        "HF_HUB_DISABLE_TELEMETRY": "1", "DO_NOT_TRACK": "1", "NEMO_TELEMETRY_ENABLED": "false",
        "TOKENIZERS_PARALLELISM": "false", "CUDA_VISIBLE_DEVICES": "",
        "NO_PROXY": LOCAL, "TIKTOKEN_CACHE_DIR": before.get("TIKTOKEN_CACHE_DIR", str(working / "tiktoken")),
        "ANONYMIZER_LOCAL_GLINER2_DEVICE": "cpu",
        "ANONYMIZER_LOCAL_GLINER2_DTYPE": "float32",
        "ANONYMIZER_LOCAL_GLINER2_ATTENTION": "standard",
    })
    os.chdir(working)


def remote(port, method, path, body=None, timeout=TIMEOUT + 15):
    with contextlib.closing(http.client.HTTPConnection(LOCAL, port, timeout=timeout)) as conn:
        conn.request(method, path, body=body, headers={"Content-Type": "application/json"})
        response = conn.getresponse()
        data = response.read(MAX_HTTP + 1)
        if len(data) > MAX_HTTP:
            raise ValueError("Oversized local endpoint response")
        return response.status, data


def json_call(port, path, data=None):
    status, raw = remote(port, "POST" if data is not None else "GET", path,
                         canonical_json(data).encode() if data is not None else None)
    if status != 200:
        raise ValueError(f"{path} returned {status}")
    return json.loads(raw)


def count_prompt_tokens(request, port):
    # Ask the very same backend to apply its effective chat template.
    if not isinstance(request.get("messages"), list):
        raise ValueError("Qwen request has no chat messages")
    if request.get("model") != LLM_MODEL or request.get("stream", False):
        raise ValueError("Unexpected Qwen model or streaming request")
    limit = request.get("max_completion_tokens", request.get("max_tokens"))
    if limit != OUTPUT or request.get("temperature") != 0.3 or request.get("top_p") != 0.95:
        raise ValueError("Unpinned outgoing Qwen sampling or generation budget")
    rendered = json_call(port, "/apply-template", request)["prompt"]
    result = json_call(port, "/tokenize", {
        "content": rendered, "add_special": True, "parse_special": True,
    })
    count = len(result["tokens"])
    if count + limit + RESERVE > CONTEXT:
        raise ValueError(f"Context overflow: {count} + {limit} + {RESERVE} > {CONTEXT}")
    return count, hashlib.sha256(rendered.encode()).hexdigest()


def relay_handler(port, name, capture):
    class Handler(BaseHTTPRequestHandler):
        def log_message(self, fmt, *args):
            pass

        def do_GET(self):
            if self.path != "/v1/models":
                return self.send_error(404)
            status, data = remote(port, "GET", self.path)
            self.reply(status, data)

        def reply(self, status, data):
            self.send_response(status)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def do_POST(self):
            if self.path != "/v1/chat/completions":
                return self.send_error(404)
            length = int(self.headers.get("Content-Length", 0))
            if not 0 < length <= MAX_HTTP:
                return self.send_error(413)
            request_raw = self.rfile.read(length)
            event = {"route": name, "request_b64": base64.b64encode(request_raw).decode(),
                     "request_sha256": hashlib.sha256(request_raw).hexdigest()}
            if name == "detector":
                req = json.loads(request_raw)
                event["detector_parameters"] = {
                    "threshold": req.get("threshold"), "flat_ner": req.get("flat_ner"),
                    "chunk_length": req.get("chunk_length", 128), "overlap": req.get("overlap", 32),
                    "batch_size": req.get("batch_size", 32),
                }
            try:
                if name == "qwen":
                    tokens, template = count_prompt_tokens(json.loads(request_raw), port)
                    event.update(prompt_tokens=tokens, rendered_prompt_sha256=template)
                status, content = remote(port, "POST", self.path, request_raw)
            except (OSError, ValueError, KeyError, http.client.HTTPException) as exc:
                status, content = 422 if isinstance(exc, ValueError) else 502, b'{"error":{"message":"N1 relay failed"}}'
                event["relay_error"] = str(exc)
            event["status"] = status
            event["response_b64"] = base64.b64encode(content).decode()
            event["response_sha256"] = hashlib.sha256(content).hexdigest()
            if status == 200 and name == "qwen":
                try:
                    decoded = json.loads(content)
                    event["usage"] = decoded.get("usage")
                    event["finish_reasons"] = [c.get("finish_reason") for c in decoded.get("choices", [])]
                except (ValueError, AttributeError, TypeError):
                    event["response_envelope_invalid"] = True
            capture(event)
            self.reply(status, content)

    return Handler


@contextlib.contextmanager
def process(command, logfile):
    with logfile.open("xb") as file:
        child = subprocess.Popen(command, stdout=file, stderr=subprocess.STDOUT)
        try:
            yield child
        finally:
            if child.poll() is None:
                child.terminate()
                try:
                    child.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    child.kill()
                    child.wait()


def await_ready(child, port, endpoint):
    limit = time.monotonic() + 180
    while child.poll() is None and time.monotonic() < limit:
        try:
            status, data = remote(port, "GET", endpoint, timeout=2)
            if status == 200:
                return json.loads(data)
        except (OSError, http.client.HTTPException):
            pass
        time.sleep(1)
    raise RuntimeError(f"Local server {port} did not become ready; inspect its log")


@contextlib.contextmanager
def relay(port, name, capture):
    with ThreadingHTTPServer((LOCAL, 0), relay_handler(port, name, capture)) as server:
        thread = threading.Thread(target=server.serve_forever)
        thread.start()
        try:
            yield f"http://{LOCAL}:{server.server_port}/v1"
        finally:
            server.shutdown()
            thread.join()


def local_configs(detector, qwen):
    # JSON is a YAML subset. Use NeMo's regular config/API, with no origin patches.
    providers = {"providers": [
        {"name": name, "endpoint": url, "provider_type": "openai", "api_key": "LOCAL"}
        for name, url in [("local-gliner2", detector), ("local-qwen", qwen)]
    ]}
    models = {"model_configs": [
        {"alias": "gliner-pii-detector", "provider": "local-gliner2", "model": GLINER,
         "skip_health_check": True,
         "inference_parameters": {"max_parallel_requests": 1, "timeout": 120}},
        {"alias": ROLE_ALIAS, "provider": "local-qwen", "model": LLM_MODEL,
         "inference_parameters": {"max_parallel_requests": 1, "max_tokens": OUTPUT,
                                  "temperature": 0.3, "top_p": 0.95, "timeout": TIMEOUT}},
    ]}
    return providers, models


def fixture():
    doc = json.loads(FIXTURE.read_bytes())
    if doc.get("schema") != 1 or doc.get("synthetic") is not True:
        raise ValueError("Only the committed synthetic N1 fixture is accepted")
    records = doc["documents"]
    if not records or len(records) > 10 or len({r["id"] for r in records}) != len(records):
        raise ValueError("Invalid fixture size or repeated ID")
    if any(set(row) != {"id", "text"} or not row["text"] for row in records):
        raise ValueError("Unexpected fixture record format")
    return records


def verify_checkout(checkout):
    def git(*args):
        return subprocess.check_output(["git", "-C", str(checkout), *args], text=True).strip()

    if git("rev-parse", "HEAD") != NEMO or git("status", "--porcelain", "--untracked-files=no"):
        raise ValueError("Wrong or modified NeMo checkout")
    return digest(checkout / "uv.lock")


def safe_json_value(obj):
    # Keep official structured model fields, fail visibly on unknown types.
    from datetime import date
    from enum import Enum
    import math
    if isinstance(obj, Enum):
        return safe_json_value(obj.value)
    if isinstance(obj, dict):
        return {str(k): safe_json_value(v) for k, v in obj.items()}
    if isinstance(obj, (list, tuple)):
        return [safe_json_value(v) for v in obj]
    if hasattr(obj, "model_dump"):
        return safe_json_value(obj.model_dump(mode="json"))
    if hasattr(obj, "tolist"):
        return safe_json_value(obj.tolist())
    if isinstance(obj, date):
        return obj.isoformat()
    if isinstance(obj, float) and not math.isfinite(obj):
        return None
    if obj is None or isinstance(obj, (str, bool, int, float)):
        return obj
    raise TypeError(f"Unserializable official trace type: {type(obj).__name__}")


def run(args):
    proof = isolated_network()
    lock = verify_checkout(args.nemo)
    if args.gguf.stat().st_size != QWEN_SIZE or digest(args.gguf) != QWEN:
        raise ValueError("Wrong Qwen GGUF")
    if digest(args.llama) != LLAMA_SHA256:
        raise ValueError("Wrong llama-server executable")
    records = fixture()
    if args.out.is_relative_to(Path(__file__).resolve().parents[2]):
        raise ValueError("Put the evidence directory outside the PseudoCraft source tree")
    args.out.mkdir(mode=0o700)
    configure_env(args.out)
    import anonymizer
    from anonymizer import Anonymizer, AnonymizerConfig, Detect, Redact, TextRecord, TextRecordsInput
    import torch

    if importlib.metadata.version("gliner2") != "2.1.0":
        raise RuntimeError("GLiNER2 2.1.0 required")
    if torch.__version__ != "2.14.1+cpu" or torch.version.cuda is not None:
        raise RuntimeError("N1 requires Torch 2.14.1+cpu from the upstream notebook constraint")
    for package, version in (("transformers", "5.8.0"), ("tokenizers", "0.22.2")):
        if importlib.metadata.version(package) != version:
            raise RuntimeError(f"N1 requires {package} {version}")
    origin = Path(anonymizer.__file__).resolve()
    if not origin.is_relative_to(args.nemo / "src"):
        raise ValueError("Install the official checkout in editable mode, not a released wheel")
    from huggingface_hub import snapshot_download
    snapshot = Path(snapshot_download(repo_id=GLINER, revision=GLINER_REV, local_files_only=True))
    if snapshot.name != GLINER_REV:
        raise ValueError("Wrong GLiNER2 revision in the provisioned cache")
    weights = {str(f.relative_to(snapshot)): digest(f) for f in sorted(snapshot.rglob("*")) if f.is_file()}
    if not weights:
        raise RuntimeError("Empty GLiNER2 cache")
    trace_lock = threading.Lock()
    evidence = {"schema": 1, "nemo_commit": NEMO, "nemo_lock_sha256": lock,
                "python": sys.version, "packages": sorted((d.metadata.get("Name") or "unknown", d.version)
                                                            for d in importlib.metadata.distributions()),
                "gliner_revision": GLINER_REV, "gliner_files_sha256": weights, "qwen_sha256": QWEN,
                "llama_binary_sha256": LLAMA_SHA256, "llama_version": subprocess.check_output(
                    [str(args.llama), "--version"], stderr=subprocess.STDOUT, text=True).strip(),
                "offline_evidence": proof, "fixture_sha256": digest(FIXTURE),
                "llm_context": CONTEXT, "llm_max_output": OUTPUT, "llm_reserve": RESERVE,
                "llm_timeout": TIMEOUT, "llm_parallel": 1, "llm_seed": 42}
    llama = [str(args.llama), "--host", LOCAL, "--port", str(QWEN_SERVER),
             "-m", str(args.gguf), "--alias", LLM_MODEL, "-c", str(CONTEXT),
             "-ngl", "0", "-np", "1", "--jinja", "--seed", "42"]
    gliner = [sys.executable, "-m", "anonymizer.engine.local_inference.gliner2.server",
              "--host", LOCAL, "--port", str(DETECTOR)]

    with process(gliner, args.out / "gliner.log") as detector, process(llama, args.out / "llama-server.log") as qwen:
        evidence["detector_metadata"] = await_ready(detector, DETECTOR, "/v1/models")
        card = evidence["detector_metadata"]["data"][0]
        if any(card.get(k) != v for k, v in {"id": GLINER, "revision": GLINER_REV,
                                                "device": "cpu", "dtype": "float32", "attention": "standard"}.items()):
            raise RuntimeError("Unexpected GLiNER2 checkpoint or runtime provenance")
        evidence["llama_props"] = await_ready(qwen, QWEN_SERVER, "/props")
        dump(args.out / "manifest.json", evidence)
        failures = 0
        for record in records:
            name = record["id"]
            if not isinstance(name, str) or not name.isascii() or not name.replace("-", "").isalnum():
                raise ValueError("Unsafe fixture ID")
            with (args.out / f"{name}.http.jsonl").open("x", encoding="utf-8") as trace:
                sequence = 0

                def capture(event):
                    nonlocal sequence
                    with trace_lock:
                        sequence += 1
                        trace.write(canonical_json(dict(event, document=name, attempt_sequence=sequence)) + "\n")
                        trace.flush()

                with relay(DETECTOR, "detector", capture) as detector_url, relay(QWEN_SERVER, "qwen", capture) as qwen_url:
                    providers, models = local_configs(detector_url, qwen_url)
                    providers_path = args.out / f"{name}.providers.json"
                    models_path = args.out / f"{name}.models.json"
                    dump(providers_path, providers)
                    dump(models_path, models)
                    engine = Anonymizer(model_providers=providers_path, model_configs=models_path)
                    config = AnonymizerConfig(detect=Detect(), replace=Redact(), emit_telemetry=False)
                    result = engine.preview(
                        config=config,
                        data=TextRecordsInput(records=[TextRecord(**record)], data_summary="Synthetic French legal documents"),
                        num_records=1,
                    )
                    rows = safe_json_value(result.trace_dataframe.to_dict(orient="records"))
                    final = safe_json_value(result.dataframe[["final_entities"]].to_dict(orient="records")) if not result.dataframe.empty else []
                    errors = safe_json_value(result.failed_records)
                    dump(args.out / f"{name}.nemo.json", {"trace": rows, "final_entities": final, "failures": errors})
                    failures += bool(errors or not final)
        return int(bool(failures))


def main():
    if not sys.platform.startswith("linux"):
        raise SystemExit("N1 reference uses a Linux kernel network namespace (e.g. WSL2)")
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--probe", action="store_true", help="test only kernel network isolation")
    p.add_argument("--nemo", type=lambda p: Path(p).resolve())
    p.add_argument("--gguf", type=lambda p: Path(p).resolve())
    p.add_argument("--llama", type=lambda p: Path(p).resolve())
    p.add_argument("--out", type=lambda p: Path(p).resolve())
    p.add_argument("--isolated", action="store_true", help=argparse.SUPPRESS)
    args = p.parse_args()
    if not args.isolated:
        os.execvp("unshare", ["unshare", "--user", "--map-root-user", "--net", "--",
                              sys.executable, str(Path(__file__).resolve()), "--isolated", *sys.argv[1:]])
    if args.probe:
        print(canonical_json(isolated_network()))
        return 0
    if not all((args.nemo, args.gguf, args.llama, args.out)):
        p.error("--nemo, --gguf, --llama and --out are required")
    return run(args)


if __name__ == "__main__":
    raise SystemExit(main())
