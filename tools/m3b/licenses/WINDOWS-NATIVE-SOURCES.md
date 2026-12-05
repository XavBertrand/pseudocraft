# Sources and terms for separately licensed native components

## ONNX Runtime 1.24.3 and Eigen (MPL-2.0)

The packaged wheel's original Microsoft terms and source-code contact route are
in the parent package's assets/ThirdPartyNotices.txt. Microsoft’s
[official NuGet 1.24.3 package metadata](https://api.nuget.org/v3-flatcontainer/microsoft.ml.onnxruntime/1.24.3/microsoft.ml.onnxruntime.nuspec)
identifies commit 3a728b75062256951b6e19ce718907cf1a1d4cf0, matching the
`3a728b7506` build id in the distributed DLL.

- [CPU Windows wheel CI at the matching source commit](https://github.com/nxp-imx/onnxruntime-imx/blob/3a728b75062256951b6e19ce718907cf1a1d4cf0/tools/ci_build/github/azure-pipelines/templates/py-win-cpu.yml)
  builds with vcpkg. The [matching Eigen vcpkg port](https://github.com/nxp-imx/onnxruntime-imx/blob/3a728b75062256951b6e19ce718907cf1a1d4cf0/cmake/vcpkg-ports/eigen3/portfile.cmake)
  pins the source below and has no patches to the Eigen headers. Its
  post-install change is to a CMake configuration filename.
- [Exact Eigen source archive from GitLab](https://gitlab.com/libeigen/eigen/-/archive/1d8b82b0740839c0de7f1242a3585e3390ff5f33/eigen-1d8b82b0740839c0de7f1242a3585e3390ff5f33.tar.gz).
  Verified SHA-256: c8adb6532fbfacd2ec1418c66404159b00c34d855bdc19cefa1f0db0e5e0aa5f.
  This is the exact archive matching the vcpkg port SHA-512. It contains the source and COPYING.MPL2. It can be obtained directly,
  without purchase or an account.
- [Mozilla Public License 2.0](https://www.mozilla.org/en-US/MPL/2.0/).

Microsoft’s separately listed native notices and source route are preserved.
The non-vcpkg s390x Eigen patches are not part of this Windows build path.

## Setup build tools and WebView2

- [NSIS license and LZMA linking exception](https://nsis.sourceforge.io/License).
  [NSIS 3.10 corresponding source and release](https://sourceforge.net/projects/nsis/files/NSIS%203/3.10/) and
  [the pinned source tree](https://github.com/kichik/nsis/tree/v310);
  [Common Public License 1.0](https://opensource.org/license/cpl1-0).
  Match the NSIS release actually used, and for its LZMA module preserve the
  exact source-access instructions required by CPL §3. Linking the stub
  does not subject the installed application to CPL.
- [Tauri CLI 2.13.0 bundler source](https://github.com/tauri-apps/tauri/blob/tauri-cli-v2.13.0/crates/tauri-bundler/src/bundle/windows/nsis/mod.rs)
  identifies its NSIS utility plugin and how the installer is selected.
  [Utility plugin 0.6.1 source and licenses](https://github.com/tauri-apps/nsis-tauri-utils/tree/0e7fc3e4bb8abef88a58c2f8a0644c75bf4334ab).
- Microsoft publishes the standalone Evergreen installer for offline
  deployment with an application. The executable, loader, and corresponding
  proprietary terms are separate from PseudoCraft. See [distribution](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution#offline-deployment)
  and [data and privacy](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/data-privacy).
  When SmartScreen is enabled, Microsoft says that WebView2 uses it and
  sends information to Microsoft to check potentially unsafe URLs and
  downloads; see the linked Microsoft privacy documentation. This statement
  does not imply that PseudoCraft sends local documents to an OCR service.
