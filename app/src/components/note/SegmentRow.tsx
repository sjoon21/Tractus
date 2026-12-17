import { memo, useEffect, useRef } from "react";
import { clickSeekTime, fmtTime, isImeKey, segText, type Segment } from "../../lib";
import { t } from "../../i18n";
import { SpeakerChip, spkStyle } from "../../Speakers";
import { SegmentEditor } from "../../TranscriptTools";
import { PolishDiff } from "../../PolishControls";
import { AI_EDITED, type PolishSuggestion } from "../../polish";
import { isMod } from "../../platform";

export const SegmentRow = memo(function SegmentRow({
  seg,
  index,
  isActive,
  isEditing,
  isFind,
  order,
  onSeek,
  onEdit,
  onEditDone,
  speaker,
  slot,
  turnStart,
  flow,
  onChip,
  suggestion,
  glowing,
  deciding,
  onDecide,
  onListen,
}: {
  seg: Segment;
  index: number;
  isActive: boolean;
  isEditing: boolean;
  isFind: boolean;
  order: number;
  onSeek: (t: number) => void;
  onEdit: (seg: Segment) => void;
  onEditDone: (seg: Segment, raw: string | null) => void;
  speaker?: string | null;
  slot?: number;
  turnStart: boolean;
  flow: boolean;
  onChip: (seg: Segment, anchor: HTMLElement) => void;
  suggestion?: PolishSuggestion;
  glowing: boolean;
  deciding: boolean;
  onDecide: (ids: string[], accept: boolean) => void;
  onListen: (start: number, end: number) => void;
}) {
  const diarized = speaker !== undefined;
  const button = useRef<HTMLButtonElement>(null);
  const refocus = useRef(false);
  useEffect(() => {
    if (!isEditing && refocus.current) {
      refocus.current = false;
      button.current?.focus();
    }
  }, [isEditing]);
  const edited = seg.corrected_text != null;
  return (
    <li
      className={`seg ${isActive ? "is-active" : ""} ${diarized && turnStart ? "is-turn" : ""} ${flow ? "is-flow" : ""} ${isFind ? "is-find" : ""} ${glowing ? "is-glow" : ""} ${suggestion ? "has-polish" : ""}`}
      data-seg={index}
      data-seg-id={seg.id}
      style={{ "--i": Math.min(order, 16), ...(diarized ? spkStyle(slot) : {}) } as React.CSSProperties}
    >
      {diarized && <SpeakerChip seg={seg} display={speaker} turnStart={turnStart} onOpen={onChip} />}
      {isEditing ? (
        <div className="seg-button is-editing">
          <time className="seg-time tnum">{fmtTime(seg.start)}</time>
          <SegmentEditor
            initial={segText(seg)}
            onDone={(raw, viaKey) => {
              refocus.current = viaKey;
              onEditDone(seg, raw);
            }}
          />
        </div>
      ) : (
        <button
          ref={button}
          className="seg-button"
          onClick={(e) => {
            const sel = window.getSelection();
            if (sel && !sel.isCollapsed && e.currentTarget.contains(sel.anchorNode)) return;
            onSeek(clickSeekTime(seg, e.detail ? caretOffset(e.currentTarget, e.clientX, e.clientY) : null));
          }}
          onDoubleClick={() => onEdit(seg)}
          onKeyDown={(e) => {
            if (e.key !== "Enter" || isMod(e) || isImeKey(e.nativeEvent)) return;
            e.preventDefault();
            onEdit(seg);
          }}
          aria-current={isActive}
          aria-keyshortcuts="Enter"
          aria-description={t("Enter로 대화 내용 수정")}
        >
          <time className="seg-time tnum">{fmtTime(seg.start)}</time>
          <span className="seg-body">
            <span className="seg-text">{segText(seg)}</span>
            {edited && (
              <span className={`seg-edited ${seg.corrected_by === "ai" ? "is-ai" : ""}`} title={t("수정 전: {text}", { text: seg.text })}>
                {seg.corrected_by === "ai" ? AI_EDITED : t("수정됨")}
              </span>
            )}
          </span>
        </button>
      )}
      {suggestion && !isEditing && <PolishDiff s={suggestion} busy={deciding} onDecide={onDecide} onListen={suggestion.flags.length ? () => onListen(seg.start, seg.end) : undefined} />}
    </li>
  );
});

function caretOffset(button: HTMLElement, x: number, y: number): number | null {
  const node = button.querySelector(".seg-text")?.firstChild;
  const r = node ? document.caretRangeFromPoint?.(x, y) : null;
  return r && r.startContainer === node ? r.startOffset : null;
}
