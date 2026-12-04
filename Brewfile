# Tractus 개발·빌드 도구. scripts/bootstrap.sh 가 이 파일을 읽어 빠진 것만 설치합니다.
# 직접 설치하려면: brew bundle --file Brewfile
# 설치 안내: docs/setup.md (English: docs/en/setup.md)
# 이미 다른 방법(rustup, nvm 등)으로 PATH에 있는 도구는 bootstrap.sh 가 건너뜁니다.

# 앱(Tauri)·순수 Rust 코어(tractus) 컴파일. cargo 가 필요합니다.
brew "rust"
# Apple Silicon MLX C++/Metal 런타임 및 C 바인딩 (tractus-mlx).
brew "mlx"
brew "mlx-c"
# 앱 프런트엔드(Vite) 빌드. 22.12 이상이 필요합니다.
brew "node"
# 앱 의존성 설치(app/pnpm-lock.yaml 을 그대로 재현).
brew "pnpm"
# 오디오 디코딩(텍스트 변환, 파일 가져오기). 앱에 넣지 않고 따로 설치합니다. (참고: 레거시 Python 패리티 시험에만 uv가 필요합니다)
brew "ffmpeg"
