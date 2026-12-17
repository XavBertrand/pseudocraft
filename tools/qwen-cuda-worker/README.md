# Optional Qwen CUDA worker

The desktop and normal benchmark build do **not** link this separate workspace.
The worker uses the same pinned `llama-cpp-2` version (0.1.161) and imports the
same native Qwen inference code as the CPU runtime. The application opens the
same verified GGUF from the model cache; the worker pack contains no weights.

Build in a Windows x64 MSVC native-toolchain environment with the chosen CUDA
SDK **on the build machine**, using a separate Cargo target directory:

```powershell
cargo build --manifest-path tools/qwen-cuda-worker/Cargo.toml --release --locked
```

The CUDA SDK and compiler are not needed on a user PC. Inspect the final PE
import graph before packaging. CUDA-related DLLs must come from the approved,
ABI-matched redistributables and be explicitly listed, hashed, and installed
alongside the executable in a versioned verified pack. Do not copy the SDK,
install a Toolkit, alter PATH, or redistribute artifacts before the applicable
licenses/notices and native PE import inventory are qualified. The NVIDIA
driver is provided by the system, not copied into the pack.

The desktop opens private anonymous stdin/stdout pipes only. There is no
shell, socket, HTTP endpoint, telemetry, document-path argument or text log.
Length-prefixed messages are bounded; the child rejects malformed frames.
A synthetic prefill with the selected CUDA backend is required before the
first prompt. A cancellation kills and reaps the worker without replaying the
request. Recoverable startup/execution failures use the unchanged CPU path.
No worker result can make a protected occurrence safe to disclose or apply a
review decision. A working GPU and measured CPU/CUDA comparison are still
needed to qualify a release; building the CPU application is not that proof.
