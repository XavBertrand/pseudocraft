# Optional CUDA provisioning for the Windows evaluation build

The portable application and its CPU paths do not import CUDA or cuDNN.
On Windows x64, the existing NVIDIA driver probe must succeed before the
opt-in background model provisioner can fetch any of these libraries. The
download setting also applies to the accelerator. The first compatible launch
with an empty accelerator cache uses CPU; restart after installation so the
provider paths are selected before ONNX Runtime initializes.

Only Microsoft and NVIDIA's original archives are downloaded. The technical
pins are derived from the exact prior supply audit
`5b9d2097a1cad32a5b03a99d9ab81bdaf34c12c5`.
`cuda-eval-upstream-win-x64.json` pins the vendor URLs and the byte count
and SHA-256 of both the archives and the selected files: ORT GPU 1.24.3,
cuDART 12.8.90, cuBLAS 12.8.4.1, cuFFT 11.3.3.83 and cuDNN 9.10.2.21 CUDA 12.
It also pins the NVIDIA licenses and ORT LICENSE/ThirdPartyNotices surviving in
the cache. See the [CUDA 12.8 NVIDIA EULA](https://docs.nvidia.com/cuda/archive/12.8.0/eula/index.html),
[cuDNN SLA](https://docs.nvidia.com/cudnn/reference/eula/) and
[ONNX Runtime 1.24.3 release](https://github.com/microsoft/onnxruntime/releases/tag/v1.24.3).
The application doesn't rehost these archives. Private evaluation packaging is
not a legal review for a public software or GPU-component release.

The CUDA Qwen worker is an isolated Windows executable built separately when
assembling the evaluation ZIP. Its exact byte count and SHA-256 are embedded in
the application build. The worker ships in `assets` only with the evaluation
build, and is verified before it is copied to the private accelerator cache
together with its verified cuDART/cuBLAS DLLs. A missing or mismatched worker
does not authorize any downloads of its dependencies. The worker shares
model cache GGUF files with CPU Qwen and uses no application or user tokens.

The two cache slots share already authenticated cuDART/cuBLAS inputs when
present, but retain isolated copies to keep DLL lookup local. Do not mix the
GPU and CPU ONNX Runtime directories. A corrupt or unexpected immutable slot
fails closed; close PseudoCraft and move the specific accelerator slot out of
the cache to trigger recovery. Packages need several GiB of free disk space
for extraction and installed files. A driver or library initialization failure
never installs a toolkit or edits PATH and is reported as a CPU fallback.

No test without a real NVIDIA GPU proves execution on CUDA. Use the actual
backend reported for each role in the application's model settings, then
disconnect the network and retest a synthetic document. Do not infer the
backend from an installed pack or build success.
