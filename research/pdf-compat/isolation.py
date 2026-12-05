"""Linux-x64 research isolation; fails closed, no production or Windows claims."""
from contextlib import ExitStack
import ctypes
import errno
import os
from pathlib import Path
import resource
import select
import signal
import subprocess
import tempfile
import time

# bwrap installs this filter AFTER building the namespace and BEFORE exec.
# Inner Python tightens it again before reading a document.
DENY = ("socket socketpair connect bind listen accept accept4 sendto sendmsg sendmmsg recvmsg "
        "recvmmsg io_uring_setup ptrace process_vm_readv process_vm_writev execveat "
        "memfd_create mount umount2 pivot_root setns unshare open_by_handle_at bpf "
        "userfaultfd keyctl add_key request_key perf_event_open pidfd_getfd vfork fork").split()

def seccomp(file_descriptor=None, seal=False):
    lib = ctypes.CDLL('libseccomp.so.2')
    lib.seccomp_init.argtypes = [ctypes.c_uint32]
    lib.seccomp_init.restype = ctypes.c_void_p
    lib.seccomp_syscall_resolve_name.argtypes = [ctypes.c_char_p]
    lib.seccomp_rule_add.argtypes = [ctypes.c_void_p, ctypes.c_uint32, ctypes.c_int, ctypes.c_uint]
    lib.seccomp_load.argtypes = [ctypes.c_void_p]
    lib.seccomp_export_bpf.argtypes = [ctypes.c_void_p, ctypes.c_int]
    lib.seccomp_release.argtypes = [ctypes.c_void_p]
    ctx = lib.seccomp_init(0x7fff0000)
    if not ctx:
        raise RuntimeError("could not initialize seccomp")
    try:
        # Worker is single-process. clone is kept for permitted runtime worker
        # threads; PID namespace teardown and process-group timeout bound them.
        for name in DENY + (['execve'] if seal else []):
            nr = lib.seccomp_syscall_resolve_name(name.encode())
            if nr < 0 or lib.seccomp_rule_add(ctx, 0x50000 | errno.EPERM, nr, 0):
                raise RuntimeError("could not define seccomp policy")
        if file_descriptor is None:
            code = lib.seccomp_load(ctx)
        else:
            code = lib.seccomp_export_bpf(ctx, file_descriptor)
        if code:
            raise RuntimeError("could not install/export seccomp")
    finally:
        lib.seccomp_release(ctx)

LIMIT_MEMORY = 896 * 1024 * 1024
LIMIT_OUTPUT = 40 * 1024 * 1024
LIBS = ("/usr/lib", "/lib", "/lib64", "/usr/share/fonts",
        "/usr/share/fontconfig", "/etc/fonts")

def run(command, ro_mounts, inp=b"", timeout=60, memory=LIMIT_MEMORY, output=LIMIT_OUTPUT, data_mounts=(), stdout_pipe=False):
    import psutil
    if len(inp) > 40 * 1024**2:
        raise ValueError("input beyond qualification budget")
    flags = ["bwrap", "--unshare-user", "--unshare-pid", "--unshare-ipc", "--unshare-uts",
             "--disable-userns", "--die-with-parent", "--clearenv", "--chdir", "/",
             "--dev", "/dev", "--setenv", "HOME", "/nonexistent", "--setenv", "LC_ALL", "C",
             "--setenv", "OMP_NUM_THREADS", "1", "--setenv", "OPENBLAS_NUM_THREADS", "1",
             "--setenv", "RAYON_NUM_THREADS", "1", "--setenv", "PYTHONDONTWRITEBYTECODE", "1",
             "--setenv", "XDG_CACHE_HOME", "/nonexistent", "--setenv", "PATH", "/nonexistent"]
    for path in LIBS:
        if Path(path).exists():
            flags.extend(("--ro-bind", path, path))
    for src,dst in ro_mounts:
        flags.extend(("--ro-bind", str(Path(src).resolve(strict=True)), dst))
    flags.extend(("--remount-ro", "/"))
    def limits():
        resource.setrlimit(resource.RLIMIT_AS, (memory,memory))
        resource.setrlimit(resource.RLIMIT_CPU, (timeout,timeout+1))
        resource.setrlimit(resource.RLIMIT_FSIZE, (output,output))
        resource.setrlimit(resource.RLIMIT_CORE, (0,0))
        resource.setrlimit(resource.RLIMIT_NOFILE, (64,64))
    start=time.monotonic()
    with tempfile.TemporaryFile() as bf, tempfile.TemporaryFile() as fi, tempfile.TemporaryFile() as fo, tempfile.TemporaryFile() as fe, ExitStack() as mounts:
        seccomp(bf.fileno())
        bf.seek(0)
        fi.write(inp); fi.seek(0)
        if len(data_mounts) > 2 or len({dst for _, dst in data_mounts}) != len(data_mounts):
            raise ValueError('invalid anonymous data mounts')
        inherited=[bf.fileno()]
        extra=[]
        for data,dst in data_mounts:
            limits_by_path = {'/in/document.pdf': 32 * 1024**2, '/evidence.json': 128 * 1024, '/native.json': 512 * 1024}
            if dst not in limits_by_path or len(data) > limits_by_path[dst]:
                raise ValueError('anonymous data mount outside its budget')
            fm = mounts.enter_context(tempfile.TemporaryFile())
            fm.write(data);fm.seek(0)
            inherited.append(fm.fileno())
            extra+=['--ro-bind-data',str(fm.fileno()),dst]
        args=flags[:-2]+extra+flags[-2:]+['--seccomp',str(bf.fileno()),'--',*map(str,command)]
        with subprocess.Popen(args, stdin=fi, stdout=subprocess.PIPE if stdout_pipe else fo,
                              stderr=fe, preexec_fn=limits, pass_fds=tuple(inherited),
                              start_new_session=True) as child:
            peak=0
            process=psutil.Process(child.pid)
            collected=bytearray()
            deadline=start+timeout
            pipe=child.stdout
            forced=None
            while child.poll() is None or pipe is not None:
                remaining=deadline-time.monotonic()
                if remaining <= 0:
                    forced=124
                    break
                try:
                    family=[process]+process.children(recursive=True)
                    peak=max(peak,sum(x.memory_info().rss for x in family))
                except (psutil.NoSuchProcess,psutil.AccessDenied):
                    pass
                if pipe is None:
                    time.sleep(min(.015, remaining))
                elif select.select([pipe], [], [], min(.015, remaining))[0]:
                    sample=os.read(pipe.fileno(), min(65536, output - len(collected) + 1))
                    if not sample:
                        pipe=None
                        continue
                    collected.extend(sample)
                    if len(collected) > output:
                        forced=125
                        break
            if forced is not None:
                try: os.killpg(child.pid,signal.SIGKILL)
                except ProcessLookupError: pass
                child.wait()
                code=forced
                collected.clear()
            else:
                code=child.returncode

        fo.seek(0); fe.seek(0)
        return code,bytes(collected) if stdout_pipe else fo.read(output+1),fe.read(64000),round((time.monotonic()-start)*1000,1),round(peak/1048576,1)
