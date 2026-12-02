// 메뉴 막대 아이콘의 설정 문구 (WORDS.md §4.16). 메뉴 자체의 글자는 Rust(tray.rs)에 있다.

import { t } from "./i18n";

export const TRAY_SHOW_LABEL = t("메뉴 막대에 Tractus 표시");
export const TRAY_KEEP_LABEL = t("창을 닫아도 메뉴 막대에 남기기");
export const TRAY_KEEP_HINT = t("창을 닫아도 녹음과 변환이 이어집니다.");
export const MINI_LABEL = t("녹음 중 작은 창 띄우기");
export const MINI_HINT = t("다른 앱을 보는 동안 화면 구석에 띄웁니다.");
export const CALL_DETECT_LABEL = t("통화가 시작되면 녹음할지 묻기");
export const CALL_DETECT_HINT = t("화상 통화나 전화가 시작되면 화면 구석에서 묻습니다.");
export const CALL_DETECT_TITLE = t("Zoom·Teams·FaceTime 통화를 감지합니다. 브라우저 통화는 캘린더에 지금 일정이 있을 때만 묻습니다.");
export const CALL_STOP_LABEL = t("통화가 끝나면 자동으로 녹음 종료");
