//! 회의록(minutes) Markdown 렌더링 도우미.

use super::SummaryWords;
use crate::pytext::parse_iso_dt;
use serde_json::Value;

// ── 회의록 (minutes) ────────────────────────────────────────────────────

pub fn minutes_topic_title(tp: &Value, n: Option<usize>, words: &SummaryWords) -> String {
    let open = tp.get("open").and_then(Value::as_bool) == Some(true);
    let title = tp.get("title").and_then(Value::as_str).unwrap_or("");
    let mark = if open {
        format!("[{}] ", words.needs_discussion)
    } else {
        String::new()
    };
    match n {
        Some(num) => format!("{num}) {mark}{title}"),
        None => format!("{mark}{title}"),
    }
}

pub fn minutes_who(action: &Value) -> String {
    let mut parts = Vec::new();
    if let Some(team) = action.get("team").and_then(Value::as_str).filter(|s| !s.is_empty()) {
        parts.push(team);
    }
    if let Some(owner) = action
        .get("owner")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        parts.push(owner);
    }
    parts.join(" · ")
}

pub fn minutes_when(transcript: &Value, fmt: &str) -> String {
    let Some(raw) = transcript.get("created_at").and_then(Value::as_str) else {
        return String::new();
    };
    parse_iso_dt(raw)
        .map(|dt| dt.format(fmt).to_string())
        .unwrap_or_default()
}

fn minutes_held(transcript: &Value, words: &SummaryWords) -> String {
    let at = minutes_when(transcript, "%Y-%m-%d %H:%M");
    let sec = transcript
        .get("audio")
        .and_then(Value::as_object)
        .and_then(|a| a.get("duration_sec"))
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let length = if sec > 0.0 {
        let mins = ((sec / 60.0).round_ties_even() as i64).max(1);
        words.duration_min.replace("{n}", &mins.to_string())
    } else {
        String::new()
    };
    [at, length]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

pub fn esc_pipe(s: &str) -> String {
    s.replace('|', "\\|")
}

fn minutes_cell(lines: &[Value]) -> String {
    lines
        .iter()
        .map(|x| {
            let txt = x.get("text").and_then(Value::as_str).unwrap_or("");
            format!("• {}", esc_pipe(txt))
        })
        .collect::<Vec<_>>()
        .join("<br>")
}

pub(crate) fn minutes_para(lines: &[Value]) -> String {
    lines
        .iter()
        .map(|x| x.get("text").and_then(Value::as_str).unwrap_or(""))
        .collect::<Vec<_>>()
        .join(" ")
}

fn minutes_body(tp: &Value, words: &SummaryWords) -> Vec<String> {
    let bg = tp
        .get("background")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut out = if bg.is_empty() {
        Vec::new()
    } else {
        vec![minutes_para(bg), String::new()]
    };
    let points = tp
        .get("points")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    for p in points {
        let label = p.get("label").and_then(Value::as_str).unwrap_or("");
        out.push(format!("- **{label}**"));
        if let Some(details) = p.get("details").and_then(Value::as_array) {
            for d in details {
                let dtxt = d.get("text").and_then(Value::as_str).unwrap_or("");
                out.push(format!("    - {dtxt}"));
                if let Some(children) = d.get("children").and_then(Value::as_array) {
                    for c in children {
                        let ctxt = c.get("text").and_then(Value::as_str).unwrap_or("");
                        out.push(format!("        - {ctxt}"));
                    }
                }
            }
        }
    }
    let approach = tp
        .get("approach")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if let Some(first) = approach.first() {
        let txt = first.get("text").and_then(Value::as_str).unwrap_or("");
        out.push(String::new());
        out.push(format!("**{}**: {txt}", words.approach_label));
    }
    if points.is_empty() && approach.is_empty() {
        let discussed = tp
            .get("discussed")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let agreed = tp
            .get("agreed")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        for x in discussed.iter().chain(agreed.iter()) {
            let txt = x.get("text").and_then(Value::as_str).unwrap_or("");
            out.push(format!("- {txt}"));
        }
    }
    while out.last().is_some_and(String::is_empty) {
        out.pop();
    }
    out
}

pub fn render_minutes_markdown(data: &Value, transcript: &Value, words: &SummaryWords) -> String {
    let m = &data["minutes"];
    let title = data.get("title").and_then(Value::as_str).unwrap_or("");
    let date = minutes_when(transcript, "%y.%m.%d");
    let heading = if date.is_empty() {
        format!("# {title}")
    } else {
        format!("# [{date}] {title}")
    };
    let mut out = vec![heading, String::new()];

    let mut head = Vec::new();
    let held = minutes_held(transcript, words);
    if !held.is_empty() {
        head.push(format!("{}: {held}", words.when_label));
    }
    if let Some(people) = data.get("attendees").and_then(Value::as_array) {
        let names: Vec<&str> = people.iter().filter_map(Value::as_str).collect();
        if !names.is_empty() {
            head.push(format!("{}: {}", words.attendees_label, names.join(", ")));
        }
    }
    if !head.is_empty() {
        out.push(head.join("  \n"));
        out.push(String::new());
    }
    if let Some(agenda) = m.get("agenda").and_then(Value::as_str).filter(|s| !s.is_empty()) {
        out.push(format!("**{}:** {agenda}", words.agenda_label));
        out.push(String::new());
    }
    if let Some(summary) = m
        .get("summary")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty())
    {
        out.push(format!("## {}", words.overview_heading));
        out.push(String::new());
        out.push(minutes_para(summary));
        out.push(String::new());
    }
    let topics = m
        .get("topics")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if topics.len() >= 2 {
        out.push(format!("## {}", words.discussion_summary_heading));
        out.push(String::new());
        out.push(format!(
            "| {} | {} | {} |",
            words.col_topic, words.col_discussion, words.col_agreed
        ));
        out.push("| --- | --- | --- |".to_string());
        for tp in topics {
            let discussed = tp
                .get("discussed")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let agreed = tp
                .get("agreed")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let open = tp.get("open").and_then(Value::as_bool) == Some(true);
            let agreed_cell = {
                let s = minutes_cell(agreed);
                if !s.is_empty() {
                    s
                } else if open {
                    format!("• {}", words.needs_discussion)
                } else {
                    String::new()
                }
            };
            out.push(format!(
                "| **{}** | {} | {} |",
                esc_pipe(&minutes_topic_title(tp, None, words)),
                minutes_cell(discussed),
                agreed_cell
            ));
        }
        out.push(String::new());
    }
    out.push(format!("## {}", words.details_heading));
    out.push(String::new());
    for (idx, tp) in topics.iter().enumerate() {
        out.push(format!("### {}", minutes_topic_title(tp, Some(idx + 1), words)));
        out.push(String::new());
        out.extend(minutes_body(tp, words));
        out.push(String::new());
    }
    let actions = m
        .get("actions")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if !actions.is_empty() {
        out.push(format!("## {}", words.next_steps_heading));
        out.push(String::new());
        out.push(format!(
            "| {} | {} | {} |",
            words.col_action, words.col_owner, words.col_notes
        ));
        out.push("| --- | --- | --- |".to_string());
        for a in actions {
            let text = a.get("text").and_then(Value::as_str).unwrap_or("");
            let who = minutes_who(a);
            let who_disp = if who.is_empty() {
                words.no_owner.as_str()
            } else {
                who.as_str()
            };
            let mut note_parts = Vec::new();
            if let Some(due) = a.get("due").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                note_parts.push(words.due_fmt.replace("{due}", due));
            }
            if let Some(note) = a.get("note").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                note_parts.push(note.to_string());
            }
            let note_str = note_parts.join(" · ");
            out.push(format!(
                "| {} | {} | {} |",
                esc_pipe(text),
                esc_pipe(who_disp),
                esc_pipe(&note_str)
            ));
        }
        out.push(String::new());
    }
    if let Some(first) = m
        .get("next_meeting")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
    {
        let txt = first.get("text").and_then(Value::as_str).unwrap_or("");
        out.push(format!("**{}:** {txt}", words.next_meeting_label));
        out.push(String::new());
    }
    let joined = out.join("\n");
    format!("{}\n", joined.trim_end_matches('\n'))
}

