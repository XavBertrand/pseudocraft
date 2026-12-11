"""N1 transport, contract, provenance and network checks, without weights."""
import base64
import hashlib
import pathlib
import subprocess
import sys
import unittest
from unittest.mock import patch

import n1


class Contract(unittest.TestCase):
    def setUp(self):
        self.body = {"model": n1.LLM_MODEL, "messages": [{"role": "user", "content": "Àï"}],
                     "max_tokens": 2048, "temperature": 0.3, "top_p": 0.95,
                     "response_format": {"type": "json_object"}}

    def test_strict_budget(self):
        with patch.object(n1, "json_call", side_effect=[{"prompt": "Àï"}, {"tokens": [1, 2]}]) as api:
            count, sha = n1.count_prompt_tokens(self.body, 5555)
            self.assertEqual((count, sha), (2, hashlib.sha256("Àï".encode()).hexdigest()))
            self.assertEqual(api.call_args_list[0].args[1], "/apply-template")
            self.assertEqual(api.call_args_list[1].args[1], "/tokenize")
        with patch.object(n1, "json_call", side_effect=[{"prompt": "Àï"}, {"tokens": [1] * n1.CONTEXT}]):
            with self.assertRaisesRegex(ValueError, "Context overflow"):
                n1.count_prompt_tokens(self.body, 5555)

    def test_sampling_and_streaming_rejected_before_backend(self):
        with self.assertRaisesRegex(ValueError, "Unpinned"):
            n1.count_prompt_tokens(dict(self.body, temperature=0), 5555)
        with self.assertRaisesRegex(ValueError, "streaming"):
            n1.count_prompt_tokens(dict(self.body, stream=True), 5555)

    def test_exact_error_bytes_capture_for_replay(self):
        observed = []
        request = n1.canonical_json(self.body).encode()
        response = '{"error":{"message":"Échec"}}'.encode()
        from http.client import HTTPConnection
        from urllib.parse import urlparse
        with patch.object(n1, "count_prompt_tokens", return_value=(3, "test")):
            with patch.object(n1, "remote", return_value=(503, response)) as backend:
                with n1.relay(5555, "qwen", observed.append) as url:
                    host = urlparse(url)
                    client = HTTPConnection(host.hostname, host.port, timeout=2)
                    try:
                        client.request("POST", "/v1/chat/completions", body=request)
                        called = client.getresponse()
                        self.assertEqual((called.status, called.read()), (503, response))
                    finally:
                        client.close()
                self.assertEqual(backend.call_args.args[-1], request)
        row, = observed
        self.assertEqual(base64.b64decode(row["request_b64"]), request)
        self.assertEqual(base64.b64decode(row["response_b64"]), response)
        self.assertEqual(row["response_sha256"], hashlib.sha256(response).hexdigest())

    def test_profile_only_local_no_optional_rewrite(self):
        providers, routes = n1.local_configs("http://127.0.0.1:8888/v1", "http://127.0.0.1:9999/v1")
        self.assertEqual({entry["name"] for entry in providers["providers"]}, {"local-gliner2", "local-qwen"})
        self.assertTrue(all(entry["endpoint"].startswith("http://127.0.0.1:") for entry in providers["providers"]))
        self.assertEqual({entry["alias"] for entry in routes["model_configs"]}, {"gliner-pii-detector", "gpt-oss-120b"})


if __name__ == "__main__":
    unittest.main()
