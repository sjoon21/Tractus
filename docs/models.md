# 모델과 라이선스

## 모델 받기

모델 가중치는 저장소에 포함하지 않습니다. 데스크톱 앱에서는 왼쪽 아래 `모델` 화면이나 `시작 점검`에서 받고, 터미널에서는 `tractus` CLI로 내려받습니다.

- **기본 저장 위치:** macOS `~/Library/Application Support/dev.tractus.app/models`, Windows `%LOCALAPPDATA%\dev.tractus.app\models` (기존 `~/Tractus/models`를 쓰던 환경은 그대로 유지)
- **위치 바꾸기:** 앱의 `모델` 화면 `위치 바꾸기…`, `tractus models move <폴더>`, 또는 `TRACTUS_MODELS_DIR` 환경변수로 바꿉니다. 받다가 끊겨도 같은 명령으로 이어서 받습니다.
- **레지스트리 원본:** [`crates/tractus-core/src/models_registry.rs`](../crates/tractus-core/src/models_registry.rs)

```bash
tractus models list                          # 설치 상태 및 용량 확인
tractus models download --preset standard    # required | standard | lite | all, 또는 모델 ID
tractus models remove aligner                # 개별 모델 삭제
tractus models prune                         # 등록되지 않은 구버전 모델 폴더 정리
```

### 프리셋 구성

| 프리셋 | macOS (Apple Silicon · MLX) | Windows (x64 · ONNX Runtime) | 용도 |
| --- | --- | --- | --- |
| `required` | 약 `2.5GB` (16GB+: `vad` + `asr-std`) / 약 `1.0GB` (8GB: `vad` + `asr-lite`) | 약 `4.4GB` (`vad` + `asr-std`) | 녹음·가져오기 → 변환 → 요약 기본 동작 |
| `lite` | 약 `1.2GB` (`vad`, `asr-lite`, `diarizer`) | 미지원 (macOS 전용) | 메모리 8GB Mac 저사양 구성 |
| `standard` | 약 `5.2GB` (`vad`, `asr-std`, `diarizer`, `aligner`, `embedding`, `voices`) | 약 `5.9GB` (`vad`, `asr-std`, `embedding`) | 권장 표준 구성 (변환 + `KURE-v3` 스마트 검색 등) |
| `all` | 약 `11.0GB` (변환 엔진 4종·임베딩 2종·화자분리·정렬·목소리 포함) | 약 `5.9GB` (`standard`와 동일) | 해당 OS의 모든 내장 모델 받기 |

- 실시간 텍스트 변환(미리보기)은 macOS 메모리 16GB 이상에서 `asr-lite`(0.6B)를 따로 필요로 하므로 `lite` 구성(8GB Mac)에서는 켜지지 않습니다.
- macOS의 변환 엔진 4종(`asr-std`, `asr-lite`, `asr-ko-mix`, `asr-ko-univa`)은 **필수 (엔진 중 하나)** 항목으로, 하나만 설치해도 텍스트 변환이 동작합니다.

## 플랫폼별 내장 모델과 라이선스

Tractus 코드는 [Apache-2.0](../LICENSE)이지만, 내려받는 AI 모델은 배포자 라이선스를 각각 따릅니다. 전체 고지 전문은 [NOTICE](../NOTICE)와 앱 `모델` 화면에서 확인하세요.

### macOS (Apple Silicon · `tractus-mlx`)

| ID | 모델 | 역할 | 크기 | 라이선스 |
| --- | --- | --- | --- | --- |
| `vad` | [Silero VAD v6 (MLX)](https://huggingface.co/mlx-community/silero-vad-v6) | 무음 기준 구간 분할 | 1.2MB | MIT |
| `asr-std` | [Qwen3-ASR 1.7B (MLX 8bit)](https://huggingface.co/mlx-community/Qwen3-ASR-1.7B-8bit) | 텍스트 변환, 표준 | 2.5GB | Apache-2.0 |
| `asr-lite` | [Qwen3-ASR 0.6B (MLX 8bit)](https://huggingface.co/mlx-community/Qwen3-ASR-0.6B-8bit) | 텍스트 변환, 저사양·실시간 미리보기 | 1.0GB | Apache-2.0 |
| `asr-ko-mix` | [BuzzASR Korean (MLX 8bit)](https://huggingface.co/voyagar/BuzzASR-korean-mlx-8bit) | 한국어 특화 변환 (Whisper 계열) | 1.7GB | MIT |
| `asr-ko-univa` | [Qwen3-ASR 1.7B Korean (MLX 8bit)](https://huggingface.co/voyagar/Qwen3-ASR-1.7B-ko-mlx-8bit) | 한국어 파인튜닝 변환 (`TeamUNIVA`) | 2.5GB | Apache-2.0 |
| `diarizer` | [Nemotron 3 Diarization (MLX)](https://huggingface.co/mlx-community/Nemotron-3-Diarization) | 참석자 구분 (최대 8명) | 199MB | [OpenMDW-1.1](https://openmdw.ai/license/1-1/) |
| `fluid` | [FluidInference speaker-diarization-coreml](https://huggingface.co/FluidInference/speaker-diarization-coreml) | 9명 이상 참석자 구분 (Core ML) | 22MB (+`tractus-diar`) | [CC-BY-4.0](https://creativecommons.org/licenses/by/4.0/) |
| `aligner` | [Qwen3-ForcedAligner 0.6B (MLX 8bit)](https://huggingface.co/mlx-community/Qwen3-ForcedAligner-0.6B-8bit) | 단어 싱크 | 1.3GB | Apache-2.0 |
| `embedding` | [KURE-v3 (MLX 8bit, Matryoshka 1024d)](https://huggingface.co/voyagar/KURE-v3-mlx-8bit) | **스마트 검색 기본값** (한국어 특화) | 1.2GB | Apache-2.0 / [OpenMDW-1.1](https://openmdw.ai/license/1-1/) |
| `embedding-qwen` | [Qwen3-Embedding 0.6B (MLX 8bit)](https://huggingface.co/mlx-community/Qwen3-Embedding-0.6B-8bit) | 스마트 검색 선택 (경량·다국어) | 649MB | Apache-2.0 |
| `voices` | [3D-Speaker CAM++ zh_en advanced](https://github.com/k2-fsa/sherpa-onnx/releases/tag/speaker-recongition-models) | 참석자 목소리 프로필 | 28MB | Apache-2.0 |

### Windows (x64 · `tractus-onnx`)

| ID | 모델 | 역할 | 크기 | 라이선스 |
| --- | --- | --- | --- | --- |
| `vad` | [Silero VAD v6 (ONNX)](https://huggingface.co/istupakov/silero-vad-onnx) | 무음 기준 구간 분할 | 1.3MB | MIT |
| `asr-std` | [Qwen3-ASR 1.7B (ONNX INT4/INT8)](https://huggingface.co/voyagar/Qwen3-ASR-1.7B-onnx-int8) | 텍스트 변환 | 4.4GB | Apache-2.0 |
| `embedding` | [KURE-v3 (ONNX INT8, Matryoshka 1024d)](https://huggingface.co/voyagar/KURE-v3-onnx-int8) | **스마트 검색** (로컬 의미 검색) | 1.5GB | Apache-2.0 / [OpenMDW-1.1](https://openmdw.ai/license/1-1/) |

- 스마트 검색은 macOS·Windows 모두 **로컬 `KURE-v3` (1024차원)**을 기본으로 사용합니다. macOS에서는 설정 › `스마트 검색 엔진` 또는 `TRACTUS_EMBED=qwen`으로 `Qwen3-Embedding 0.6B`로 전환할 수 있습니다.
- `BuzzASR Korean`(`asr-ko-mix`)은 Whisper 계열이라 사전 단어(`hotwords`)를 쓰지 않습니다.

<details>
<summary><b>ASR 모델 선정 근거 (Phase 0 실측, 2026-10-02, Apple M3 16GB)</b></summary>

숫자는 낮을수록 좋습니다. 상세 조건과 데이터셋 구성은 [docs/benchmark.md](benchmark.md)와 [초기 설계 기록 §8](history/architecture-decisions.md)에 있습니다.

| 모델 | 한국어 회의 CER | 한·영 혼용 MER | 영어 회의 WER | 1시간 회의 처리 시간 | 피크 메모리 |
| --- | --- | --- | --- | --- | --- |
| Qwen3-ASR-1.7B (표준) | 9.49% | 24.1 | 9.50% | 8.2분 | 3.6 GB |
| Qwen3-ASR-0.6B (저사양) | 11.47% | 26.1 | 10.14% | 3.3분 | 2.0 GB |
| Whisper-large-v3-turbo (대조군, 미채택) | 14.92% | 26.6 | 14.28% | 6.0분 | 2.2 GB |
| Nemotron 3.5 ASR 0.6B (참고, 미채택) | 10.93% | 45.1 | 14.13% | 7.6분 | 2.0 GB |

- 언어는 자동 감지가 기본입니다. 한국어로 고정하면 영어 발화를 번역하거나 반복 루프에 빠졌습니다.
- 사전 단어를 `hotwords`로 주입해 용어 재현율을 72%에서 84%로 높였습니다.
- 참석자 구분: AI Hub 7명 세션에서 7/7명·DER 7.6%(Nemotron), 17명 세션에서 혼동률 28.5% → 6.9%(FluidAudio).

</details>

## 오픈소스와 공개 모델

Tractus는 아래 오픈소스 소프트웨어와 공개 모델 위에 구축했습니다. 상세 고지는 [NOTICE](../NOTICE)에서 확인할 수 있습니다.

- **공개 AI 모델:** [Qwen3-ASR · ForcedAligner · Embedding](https://huggingface.co/Qwen) (Alibaba Qwen), [KURE-v3](https://huggingface.co/nlpai-lab/KURE-v3) (Korea Univ. `nlpai-lab`), [Silero VAD](https://github.com/snakers4/silero-vad), [NVIDIA Nemotron 3 Diarization](https://huggingface.co/nvidia/Nemotron-3-Diarization), [FluidInference/FluidAudio](https://github.com/FluidInference/FluidAudio) (`pyannote community-1`), [3D-Speaker CAM++](https://modelscope.cn/models/iic/speech_campplus_sv_zh_en_16k-common_advanced)
- **로컬 추론 런타임:** [MLX / mlx-c](https://github.com/ml-explore/mlx) (macOS Apple Silicon Metal), [ONNX Runtime / ort](https://onnxruntime.ai) (Windows / 크로스플랫폼)
- **Rust 코어·검색·통신·CLI:** `tractus-*` 워크스페이스, [`rusqlite`](https://github.com/rusqlite/rusqlite), [`sqlite-vec`](https://github.com/asg017/sqlite-vec), [`reqwest`](https://github.com/seanmonstar/reqwest) + [`rustls`](https://github.com/rustls/rustls), [`tokenizers`](https://github.com/huggingface/tokenizers), [FFmpeg](https://ffmpeg.org) (별도 프로세스 호출, Windows 설치본은 최소 LGPL-2.1+ 빌드 동봉)
- **데스크톱 UI:** [Tauri 2](https://tauri.app), [React](https://react.dev), [Vite](https://vite.dev), [Tailwind CSS](https://tailwindcss.com), [shadcn/ui](https://ui.shadcn.com), [Lucide](https://lucide.dev), [Lobe Icons](https://github.com/lobehub/lobe-icons), [Pretendard](https://github.com/orioncactus/pretendard)
- **벤치마크 데이터셋:** [FLEURS](https://huggingface.co/datasets/google/fleurs), [HiKE](https://huggingface.co/datasets/thetaone-ai/HiKE), [AMI](https://huggingface.co/datasets/edinburghcstr/ami), [AI Hub 회의 음성](https://www.aihub.or.kr/aihubdata/data/view.do?dataSetSn=464)
- 설계 시 참고한 프로젝트는 [docs/roadmap.md](roadmap.md)에 적었습니다.
