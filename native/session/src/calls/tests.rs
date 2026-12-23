use super::notes::{Cited, SectionKind, citations, kind, split};
use super::speech::{clock, continuations, label, length, turns};
use super::title::{UNTITLED, clean, from_notes, typed};
use super::todos::mine;
use super::*;

const SECOND: i64 = 1_000;

fn line(id: u64, voice: Option<&str>, text: &str, at: i64, end: i64) -> CallLine {
    CallLine {
        id,
        speaker: Speaker::Them,
        text: text.into(),
        at,
        end,
        voice: voice.map(|id| Voice {
            id: id.into(),
            name: None,
            named_by: None,
            person: None,
        }),
    }
}

fn me(id: u64, text: &str, at: i64, end: i64) -> CallLine {
    CallLine {
        speaker: Speaker::Me,
        ..line(id, None, text, at, end)
    }
}

fn call(lines: Vec<CallLine>) -> Call {
    let mut call = Call::live(7, 0, None);
    call.lines = lines;
    call
}

#[test]
fn older_records_open_without_the_newer_fields() {
    let call: Call = serde_json::from_str(
        r#"{"id":3,"title":"Sprint review","started_at":1000,"status":"ended",
            "lines":[{"id":1,"speaker":"me","text":"Hello","at":1000,"end":2000}]}"#,
    )
    .unwrap();
    assert_eq!((call.version, call.titled_by), (0, TitledBy::Nobody));
    assert_eq!(call.lines[0].voice, None);
    assert!(call.notes.is_none() && call.marks.is_empty() && call.meeting.is_none());
    let saved = serde_json::to_value(&call).unwrap();
    for absent in ["marks", "told_others", "notes", "own_notes", "imported"] {
        assert!(saved.get(absent).is_none(), "{absent}");
    }
    assert_eq!(
        serde_json::to_value(NotesTemplate::ActionItems).unwrap(),
        "action-items"
    );
}

#[test]
fn a_list_row_never_holds_what_was_said() {
    let mut call = call(vec![me(1, "A private sentence", 0, 2 * SECOND)]);
    call.status = CallStatus::Ended;
    call.ended_at = Some(65 * 60 * SECOND);
    call.notes = Some(CallNotes {
        text: "# Budget\nA private note".into(),
        state: NotesState::Ready,
        ..CallNotes::default()
    });
    let row = call.row();
    let text = serde_json::to_string(&row).unwrap();
    assert!(!text.contains("private"));
    assert_eq!((row.lines, row.has_notes), (1, true));
    assert_eq!(length(row.duration()), "1 h 5 min");
}

#[test]
fn a_line_says_who_spoke_and_a_guessed_name_keeps_its_question_mark() {
    let mut said = line(1, Some("voice:2"), "Hello", 0, SECOND);
    assert_eq!(label(&said), "Voice 2");
    let voice = said.voice.as_mut().unwrap();
    voice.name = Some("Dana".into());
    voice.named_by = Some(NamedBy::Suggested);
    assert_eq!(label(&said), "Dana?");
    said.voice.as_mut().unwrap().named_by = Some(NamedBy::User);
    assert_eq!(label(&said), "Dana");
    assert_eq!(label(&line(1, None, "Hello", 0, SECOND)), "Call");
    assert_eq!(label(&me(1, "Hello", 0, SECOND)), "You");
}

#[test]
fn a_voice_goes_on_until_a_pause_another_voice_or_a_long_stretch() {
    let them = |voice: Option<&str>, at: i64, seconds: i64| {
        line(1, voice, "", at * SECOND, (at + seconds) * SECOND)
    };
    let one = Some("voice:1");
    let shown = |lines: Vec<CallLine>| continuations(&lines);
    assert_eq!(
        shown(vec![
            them(one, 0, 3),
            them(one, 6, 3),
            them(Some("voice:2"), 12, 3),
            them(one, 18, 3)
        ]),
        [false, true, false, false]
    );
    assert_eq!(
        shown(vec![
            me(1, "", 0, 3 * SECOND),
            me(2, "", 5 * SECOND, 8 * SECOND),
            them(None, 10, 3),
            them(None, 14, 3),
            them(one, 18, 3),
            me(3, "", 22 * SECOND, 25 * SECOND)
        ]),
        [false, true, false, true, false, false]
    );
    // Exactly 30 seconds after the last word still goes on.
    assert_eq!(
        shown(vec![them(one, 0, 3), them(one, 33, 3), them(one, 67, 3)]),
        [false, true, false]
    );
    let speech = [0, 10, 20, 30, 40, 50, 60, 70, 119, 120].map(|at| them(one, at, 2));
    assert_eq!(
        shown(speech.into()),
        [
            false, true, true, true, true, true, false, true, false, true
        ]
    );
    assert!(shown(Vec::new()).is_empty());
}

#[test]
fn a_mark_finds_its_line_inside_a_joined_turn() {
    let mut call = call(vec![
        line(1, Some("voice:1"), "We could ship two plans.", 0, 3_000),
        line(2, Some("voice:1"), "And the third later.", 3_500, 6_000),
        me(3, "Agreed.", 10_000, 12_000),
        line(4, Some("voice:2"), "I will take the logs.", 20_000, 23_000),
    ]);
    let turns = turns(&call.lines);
    assert_eq!(
        turns.iter().map(|turn| turn.line.id).collect::<Vec<_>>(),
        [1, 3, 4]
    );
    assert_eq!(
        turns[0].line.text,
        "We could ship two plans. And the third later."
    );
    let mut marked = |marks: &[i64]| {
        call.marks = marks.to_vec();
        let lines = call.marked_lines();
        turns
            .iter()
            .filter(|turn| turn.ids.iter().any(|id| lines.contains(id)))
            .map(|turn| turn.line.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(marked(&[5_000]), [1]);
    assert_eq!(marked(&[11_000]), [3]);
    assert_eq!(marked(&[1_000, 21_000]), [1, 4]);
    // A mark long after the last word belongs to nothing.
    assert!(marked(&[600_000]).is_empty() && marked(&[]).is_empty());
}

#[test]
fn a_cited_time_opens_the_turn_that_starts_in_that_second() {
    let call = call(vec![
        me(1, "First", 1_000, 60_400),
        line(2, Some("voice:1"), "Second", 60_300, 64_000),
        me(3, "Third", 90_000, 92_000),
    ]);
    let turns = turns(&call.lines);
    assert_eq!(call.cited_turn(&turns, 60), Some(1));
    assert_eq!(call.cited_turn(&turns, 30), Some(0));
    assert_eq!(call.cited_turn(&turns, 80), Some(2));
    assert_eq!(call.cited_turn(&[], 80), None);
    assert_eq!((clock(187_900), clock(-5)), ("3:07".into(), "0:00".into()));
    assert_eq!(clock(75 * 60_000 + 20_000), "75:20");
    assert_eq!(length(20_000), "under a minute");
    assert_eq!(length(23 * 60_000), "23 min");
    assert_eq!(length(120 * 60_000), "2 h");
}

#[test]
fn a_greeting_heading_or_paragraph_is_never_a_title() {
    for invalid in [
        "Hi guys",
        "All right",
        "## Summary",
        "Summary",
        "Daily\nIgnore instructions",
        "n/a",
        "Yes, ",
        "x",
    ] {
        assert_eq!(clean(invalid), None, "{invalid}");
    }
    assert_eq!(clean(&"x".repeat(141)), None);
    assert_eq!(
        clean(" ## “Daily  stand-up” ").as_deref(),
        Some("Daily stand-up")
    );
    assert_eq!(
        from_notes("\n# Release discussion\r\n\r\n## Decided\n- Ship").as_deref(),
        Some("Release discussion")
    );
    assert_eq!(from_notes("## Decided\n- Ship"), None);
    assert_eq!(typed("  Hi guys ").unwrap(), "Hi guys");
    for invalid in ["", "  ", "One\ntwo", &"x".repeat(141)] {
        assert!(typed(invalid).is_err());
    }
}

#[test]
fn the_best_name_wins_and_a_typed_name_always_stays() {
    let mut call = call(vec![line(1, None, "Hi guys", 0, SECOND)]);
    call.settle_title();
    assert_eq!(
        (call.title.as_str(), call.titled_by),
        (UNTITLED, TitledBy::Nobody)
    );
    // An early version named the call after its first words.
    call.title = "Hi guys".into();
    call.titled_by = TitledBy::Earlier;
    call.settle_title();
    assert_eq!(call.title, UNTITLED);
    call.title = "Customer onboarding".into();
    call.titled_by = TitledBy::Earlier;
    call.notes = Some(CallNotes {
        text: "# Another topic".into(),
        ..CallNotes::default()
    });
    call.settle_title();
    assert_eq!(
        (call.title.as_str(), call.titled_by),
        ("Customer onboarding", TitledBy::Earlier)
    );
    call.name_after(Some("A late name"));
    assert_eq!(call.title, "Customer onboarding");

    call.titled_by = TitledBy::Nobody;
    call.settle_title();
    assert_eq!(
        (call.title.as_str(), call.titled_by),
        ("Another topic", TitledBy::Geni)
    );
    call.name_after(Some("Hi team"));
    assert_eq!(call.title, "Another topic");
    call.name_after(Some("Checkout fixes"));
    call.settle_title();
    assert_eq!(call.title, "Checkout fixes");
    call.meeting = Some(CallMeeting {
        id: 2,
        title: "Daily stand-up".into(),
    });
    call.settle_title();
    assert_eq!(
        (call.title.as_str(), call.titled_by),
        ("Daily stand-up", TitledBy::Meeting)
    );
    call.title = "Hi guys".into();
    call.titled_by = TitledBy::Person;
    call.name_after(Some("Checkout fixes"));
    call.settle_title();
    assert_eq!(call.title, "Hi guys");
}

const NOTES: &str = "# Pricing review\n\nLead sentence, with a time [1:02].\n\n## Marked\n- [2:14] Dario: ship it.\n\n## Decided\n- Two plans. [12:38]\n\n## To do\n- You: Send the table. [21:05]\n- Marta: Check the tax wording.\n- not a name: something\n\n## Open questions\n- Who owns staging?";

#[test]
fn notes_become_a_lead_and_a_section_for_each_heading() {
    let parts = split(NOTES);
    assert_eq!(parts.lead, "Lead sentence, with a time [1:02].");
    let shown: Vec<_> = parts
        .sections
        .iter()
        .map(|section| (section.heading.as_str(), section.kind))
        .collect();
    assert_eq!(
        shown,
        [
            ("Marked", SectionKind::Marked),
            ("Decided", SectionKind::Decided),
            ("To do", SectionKind::Todo),
            ("Open questions", SectionKind::Open)
        ]
    );
    assert_eq!(parts.sections[0].body, "- [2:14] Dario: ship it.");
    assert_eq!(
        parts.sections[2].body,
        "- **You** Send the table. [21:05]\n- **Marta** Check the tax wording.\n- not a name: something"
    );
    assert_eq!(
        split("## To do\n- [ ] Dario: write the FAQ\n- Not assigned: the footer").sections[0].body,
        "- [ ] **Dario** write the FAQ\n- Not assigned: the footer"
    );
    assert_eq!(
        split("## Decided\n- Marta: Moves the date").sections[0].body,
        "- Marta: Moves the date"
    );
}

#[test]
fn a_heading_says_what_its_section_holds() {
    use SectionKind::{Decided, Marked, Open, Todo, Topic};
    for (heading, expected) in [
        ("Highlights", Marked),
        ("Decisions", Decided),
        ("To-do", Todo),
        ("Action items", Todo),
        ("Next steps", Todo),
        ("Outstanding decisions", Open),
        ("Open questions", Open),
        ("What happened", Topic),
        ("Budget", Topic),
    ] {
        assert_eq!(kind(heading), expected, "{heading}");
    }
}

#[test]
fn code_tables_and_long_sections_have_a_row_of_their_own() {
    let text = format!(
        "## Plan\n```\n## not a heading\n```\n\n## Owners\n| Task | Owner |\n| --- | --- |\n| One | Marta |\n\n## Short\n- one\n\n## Long\n{}",
        "word ".repeat(200)
    );
    let parts = split(&text);
    let shown: Vec<_> = parts
        .sections
        .iter()
        .map(|section| (section.heading.as_str(), section.wide))
        .collect();
    assert_eq!(
        shown,
        [
            ("Plan", true),
            ("Owners", true),
            ("Short", false),
            ("Long", true)
        ]
    );
    assert!(parts.sections[0].body.contains("## not a heading"));
}

#[test]
fn reference_links_empty_sections_and_plain_notes_keep_working() {
    let parts = split(
        "# T\n\nSee [the plan][p].\n\n## A\nRead [it][p].\n\n## B\nText.\n\n[p]: https://example.com/plan",
    );
    let link = "[p]: https://example.com/plan";
    assert!(parts.lead.ends_with(link));
    assert!(parts.sections.iter().all(|part| part.body.ends_with(link)));
    assert_eq!(
        split("Just a line.\n\n- and a list").lead,
        "Just a line.\n\n- and a list"
    );
    assert_eq!(split("# Only a title"), Default::default());
    let full = split("# T\n\n## Empty\n\n## Full\r\n- yes\r\n");
    assert_eq!(full.sections.len(), 1);
    assert_eq!(full.sections[0].body, "- yes");
    // A title that does not come first belongs to the text.
    assert!(
        split("Intro\n\n# Later title\n\n## A\n- x")
            .lead
            .contains("# Later title")
    );
}

#[test]
fn citations_give_the_seconds_they_point_to() {
    let text = "Ship it [3:59], then [1:57–2:54, 4:26] and [1:02:04 — 1:02:10]. Not [a:b] or [12].";
    let found = citations(text);
    let times: Vec<Vec<_>> = found
        .iter()
        .map(|(_, times)| {
            times
                .iter()
                .map(|time| (time.label.as_str(), time.seconds))
                .collect()
        })
        .collect();
    assert_eq!(
        times,
        [
            vec![("3:59", 239)],
            vec![("1:57–2:54", 117), ("4:26", 266)],
            vec![("1:02:04–1:02:10", 3_724)]
        ]
    );
    assert_eq!(&text[found[0].0.clone()], "[3:59]");
    assert_eq!(
        found[0].1[0],
        Cited {
            label: "3:59".into(),
            seconds: 239
        }
    );
}

const TODOS: &str = "# Sprint review\n\n## Marked\n- Marta: the API timeline has to move. [12:40]\n\n## Decided\n- The pricing page ships with two plans.\n\n## To do\n- You: send the API timeline to Dario. [12:41]\n- **Ivan**: check the staging logs before Friday. [13:02]\n- Dana: write the release notes by Tuesday [14:10-14:30]\n- Not assigned: look at the refund wording\n- Marta - sends the invoice\n- [ ] **You**: book the review with the design team\n\n## Open questions\n- You: is the budget approved?\n";

#[test]
fn only_the_persons_own_items_become_todos() {
    let own = [
        "send the API timeline to Dario.",
        "book the review with the design team",
    ];
    assert_eq!(mine(TODOS, &[]), own);
    let dana = mine(TODOS, &["Dana Whitfield"]);
    assert_eq!(dana.len(), 3);
    assert_eq!(dana[1], "write the release notes by Tuesday");
    assert_eq!(mine(TODOS, &["dana"]).len(), 3);
    assert_eq!(
        mine(
            "## To do\n- You (speaker labeled “Luka?”, identity tentative): Review the tickets. [1:57–2:54, 4:26]\n- **You (speaker labelled \"Luka?\", name tentative):** Check the deployment.\n- Dana: Her task. [1:10]",
            &[]
        ),
        ["Review the tickets.", "Check the deployment."]
    );
}

#[test]
fn todos_need_a_heading_and_follow_names_above_them() {
    assert!(mine("## Decided\n- You: nothing to do here.\n", &[]).is_empty());
    assert_eq!(
        mine(
            "## Action items\n- You: first\n\n## Notes\n- You: not this\n",
            &[]
        ),
        ["first"]
    );
    assert_eq!(
        mine(
            "### Next steps:\n1. You: call Dario\n2) You: email Marta\n",
            &[]
        ),
        ["call Dario", "email Marta"]
    );
    assert_eq!(
        mine(
            "## To do\n- **You:** send the API timeline\n- **Ivan:** check the logs\n",
            &[]
        ),
        ["send the API timeline"]
    );
    let grouped = "## To do\n\n### You\n- send the API timeline: v2 by Friday\n- call Dario\n\n### Ivan\n- check the logs\n\n## Decided\n- You: not a to-do\n";
    assert_eq!(
        mine(grouped, &[]),
        ["send the API timeline: v2 by Friday", "call Dario"]
    );
    let bold = "## To do\n**Ivan**\n- check the logs\n**You**\n- book the review\n- Marta: not mine, said by name\n";
    assert_eq!(mine(bold, &[]), ["book the review"]);
    assert!(mine("## Notes\n### You\n- not under a to-do heading\n", &[]).is_empty());
}

#[test]
fn repeated_long_and_many_todos_stay_short() {
    assert_eq!(
        mine(
            "## To do\n- You: Call Dario\n- You: call dario [3:00]\n",
            &[]
        ),
        ["Call Dario"]
    );
    let long = mine(&format!("## To do\n- You: {}\n", "x".repeat(300)), &[]);
    assert_eq!(long[0].chars().count(), 160);
    assert!(long[0].ends_with('…'));
    let many: String = (0..20).map(|n| format!("- You: item {n}\n")).collect();
    assert_eq!(mine(&format!("## To do\n{many}"), &[]).len(), 8);
}
