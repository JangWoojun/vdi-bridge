# 빌드와 배포

모든 빌드 명령은 저장소 루트에서 시작한다. 앱의 첫 연결과 패치 적용은 [빠른 시작](../README.md#설치-및-빠른-시작)을 참고한다.

Node.js와 npm, Rust/Cargo stable, 플랫폼 빌드 도구가 필요하다. macOS에는 Xcode 명령줄 도구를, Windows에는 MSVC C++ 빌드 도구와 Windows SDK 및 개발용 WebView2를 설치한다. 두 잠금 파일을 사용해 저장소 루트에서 실행한다. [Tauri 개발 환경](https://v2.tauri.app/start/prerequisites/)

```sh
npm ci
npm run tauri -- dev
```

```sh
npm run build
cd src-tauri
cargo fmt --check
cargo check --locked
cargo test --locked
cargo clippy --all-targets --locked -- -D warnings
```

### macOS

최소 지원 설정은 macOS 12.0이다. 이번 arm64 실행 파일의 최소 OS 값도 12.0으로 확인했다. 앱은 운영체제의 WKWebView를 쓴다. 루트에서 `npm run tauri -- build --bundles app`을 실행하면 호스트 아키텍처의 `src-tauri/target/release/bundle/macos/VDI Bridge.app`이 생긴다. 대상을 지정하려면 `rustup target add aarch64-apple-darwin` 또는 `rustup target add x86_64-apple-darwin` 후 빌드 명령에 `--target <대상>`을 붙인다. 이때 결과는 `target/<대상>/release/bundle/macos/` 아래에 있다. Intel 장비와 최소 OS에서는 별도 기동 확인이 필요하다.

외부 배포에는 Apple Developer ID Application 인증서와 개인키, 공증 자격증명이 필요하다. 배포 환경의 키체인에 인증서와 개인키를 설치하고 `APPLE_SIGNING_IDENTITY`를 지정한다. App Store Connect를 사용한다면 공증용 `APPLE_API_ISSUER`, `APPLE_API_KEY`, `APPLE_API_KEY_PATH`를 배포 환경에 설정한다. 릴리스 빌드를 다시 실행해 공증과 티켓 스테이플 결과를 확인한다. 배포 전 `codesign --verify --deep --strict --verbose=2 "VDI Bridge.app"`, `xcrun stapler validate "VDI Bridge.app"`, `spctl --assess --type execute -v "VDI Bridge.app"`을 확인한다. 이 저장소의 로컬 빌드는 Developer ID 서명 및 공증 검수를 거치지 않았다. [Tauri macOS 서명 및 공증](https://v2.tauri.app/distribute/sign/macos/)

### Windows 및 인터넷이 차단된 VDI

Windows 빌드 호스트에서 아래 명령 중 하나를 실행한다. 설치 파일은 `src-tauri/target/release/bundle/nsis/`에 생긴다. 대상 VDI의 CPU 아키텍처에 맞는 설치 파일을 반입한다.

| 배포 환경 | 저장소 루트에서 실행할 명령 | 설치 전 확인 |
| --- | --- | --- |
| 호환 WebView2 사전 설치 | `npm run tauri -- build --bundles nsis` | 기본 설정은 `skip`이다. 이미 있는 WebView2를 사용한다. |
| 오프라인 Evergreen 설치 | `npm run tauri -- build --bundles nsis --config src-tauri/offlineInstaller.json` | 빌드 시 전체 런타임 설치 관리자를 확보해 포함한다. 대상에서 인터넷 없이 설치할 수 있는지 확인한다. |
| 고정 런타임 동봉 | `npm run tauri -- build --bundles nsis --config src-tauri/fixedRuntime.json` | 빌드 전에 대상 아키텍처용 Fixed Version을 풀어 `src-tauri/WebView2/msedgewebview2.exe`와 동반 파일을 준비한다. 배포자가 런타임 보안 업데이트를 관리한다. |

온라인 bootstrapper만 들고 가면 차단된 VDI에서 런타임을 내려받을 수 없다. 호환 WebView2가 없으면 앱의 단일 `.exe`만 복사해도 실행이 보장되지 않는다. NSIS의 기본 현재 사용자 설치 모드로 일반 사용자 계정에서 설치하고 같은 계정으로 실행한다. **기기·설정 → 이 PC의 역할 → 이 PC 정보**에서 Git 설치 여부를 확인한다. 조직 정책이 설치나 WebView2 등록을 막으면 관리 부서가 승인한 설치 경로를 사용한다. 런타임 동봉본은 사전 설치용보다 커진다. 이번 릴리스의 Windows 설치본 크기와 동작은 실측하지 않았다. 외부 배포 시 별도의 Windows 코드 서명 자격증명으로 설치본과 바이너리에 서명하고 서명자와 타임스탬프를 확인한다. [Tauri Windows 설치 프로그램](https://v2.tauri.app/distribute/windows-installer/), [Windows 코드 서명](https://v2.tauri.app/distribute/sign/windows/)

## 배포 전 실기 확인

| 이번 측정에서 확인하지 않은 환경 | 재현 절차와 통과 조건 |
| --- | --- |
| Windows 10/11 및 PowerShell 5.1 | 일반 사용자로 설치해 두 역할을 실행한다. 한글, 공백, 따옴표가 포함된 테스트 경로에서 검사 후 적용과 별도 커밋 명령을 Windows PowerShell 5.1로 실행한다. 적용 결과 확인과 완료 코드 회신까지 대조한다. |
| 오프라인 WebView2 설치 | 외부망을 끈 깨끗한 VM 스냅샷에서 사전 설치용, 오프라인 설치 관리자, 고정 런타임을 각각 시험한다. 런타임 유무와 설치 계정, 앱 창이 뜨는지 기록한다. |
| Credential Manager 및 DPAPI | 테스트 계정에서 **내 기기 지문과 인증 정보**의 저장 방식을 확인한다. 재시작 후 지문이 같은지 확인하고 자격 증명 저장이 제한된 별도 테스트 계정에서 DPAPI 대체 저장을 검증한다. |
| 실제 VDI 클립보드 정책 | 승인된 양방향에서 한 줄 전달 코드와 조각으로 나눈 전달 코드를 각각 전송한다. 직접 읽기가 제한되면 수동 입력을 시험한다. 잘린 조각을 빼면 가져오기가 실패하고 모든 조각을 채우면 성공해야 한다. |
| 서로 다른 기기의 MagicDNS | 같은 tailnet의 실제 두 기기에서 이름과 포트로 지문을 읽고 승인한다. 패치와 완료 코드를 왕복한 뒤 등록을 해제해 다운로드가 거부되는지 확인한다. |
| Windows 배율과 지원 macOS | Windows 배율 125%, 150%, 175%, 200%에서 다섯 화면의 스크롤, 버튼, 대화상자, 한글 줄바꿈을 확인한다. Intel Mac과 macOS 12 환경에서도 설치와 첫 기동을 확인한다. |
