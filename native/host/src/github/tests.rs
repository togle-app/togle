//! A made-up GitHub CLI stands in for the real one. No test asks GitHub or
//! uses the sign-in of this computer.
use super::*;

/// Builds a program of the tests into this folder.
pub(crate) fn pretend(folder: &Path, source: &str) -> PathBuf {
    let program = folder.join(format!("{source}{}", std::env::consts::EXE_SUFFIX));
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../tests/{source}.rs"));
    let built = Command::new(std::env::var_os("RUSTC").unwrap_or("rustc".into()))
        .arg("--edition=2024")
        .arg(source)
        .arg("-o")
        .arg(&program)
        .status()
        .unwrap();
    assert!(built.success());
    program
}

#[test]
fn every_question_only_reads_and_names_its_repository() {
    let branch = Branch::new("release/next").unwrap();
    let from = "--repo=github.com/acme/app";
    let lines = [
        Question::Repository,
        Question::PullRequests,
        Question::ForReview,
        Question::PullRequest(12),
        Question::Runs(&branch),
        Question::Checks(&branch),
        Question::Releases,
    ]
    .map(|question| question.arguments("acme/app"));
    let expected: [&[&str]; 7] = [
        &[
            "api",
            "--hostname=github.com",
            "--method=GET",
            "--jq={id,full_name,default_branch}",
            "repos/acme/app",
        ],
        &[
            "pr",
            "list",
            from,
            "--state=open",
            "--limit=20",
            "--json=number,title,author,isDraft,reviewDecision,updatedAt",
        ],
        &[
            "pr",
            "list",
            from,
            "--search=is:open review-requested:@me",
            "--limit=20",
            "--json=number,title,author,isDraft,reviewDecision,updatedAt",
        ],
        &["pr", "view", from, "--json=statusCheckRollup", "12"],
        &[
            "run",
            "list",
            from,
            "--branch=release/next",
            "--limit=10",
            "--json=databaseId,workflowName,displayTitle,status,conclusion,createdAt",
        ],
        &[
            "api",
            "--hostname=github.com",
            "--method=GET",
            "--jq=[.check_runs[]|{name,status,conclusion}]",
            "repos/acme/app/commits/release%2Fnext/check-runs?per_page=50",
        ],
        &[
            "release",
            "list",
            from,
            "--limit=3",
            "--json=tagName,name,isDraft,isPrerelease,publishedAt",
        ],
    ];
    for (line, expected) in lines.iter().zip(expected) {
        assert_eq!(line, expected);
    }
}

#[test]
fn a_branch_can_not_become_an_option_or_another_address() {
    for good in ["main", "release/2.1", "feature/größe", "a_b-c"] {
        assert!(Branch::new(good).is_some(), "{good}");
    }
    for bad in [
        "",
        "-R",
        "--repo=other/one",
        "/main",
        "main/",
        "../main",
        "a..b",
        "a//b",
        "a b",
        "a\nb",
        "a?b",
        "a#b",
        "a%2Fb",
        "a@{1}",
        "a:b",
        "a\\b",
        "{owner}",
        "a;b",
        "a|b",
        "$a",
        "`a`",
        ".git",
    ] {
        assert!(Branch::new(bad).is_none(), "{bad}");
    }
    let odd = Branch::new("größe/x").unwrap();
    assert_eq!(odd.part(), "gr%C3%B6%C3%9Fe%2Fx");
}

#[test]
fn an_unknown_result_never_counts_as_passed() {
    let checks = r#"[{"name":"a","status":"completed","conclusion":"success"},
        {"name":"b","status":"completed","conclusion":"timed_out"},
        {"context":"c","state":"ERROR"},
        {"name":"d","status":"completed","conclusion":"brand_new"},
        {"name":"e","status":"queued","conclusion":""},
        {"name":"f","status":"completed","conclusion":"cancelled"},
        {}]"#;
    let checks: Vec<One> = serde_json::from_str(checks).unwrap();
    let expected = Checks {
        passed: 1,
        running: 3,
        stopped: 1,
        failed: vec!["b".into(), "c".into()],
    };
    assert_eq!(Checks::of(&checks), expected);
}

#[test]
fn each_failure_is_told_apart() {
    for (code, words, expected) in [
        (4, "", Trouble::SignedOut),
        (1, "gh: Bad credentials (HTTP 401)", Trouble::SignedOut),
        (1, "gh: Not Found (HTTP 404)", Trouble::NoAccess),
        (
            1,
            "GraphQL: Could not resolve to a Repository with the name 'acme/app'. (repository)",
            Trouble::NoAccess,
        ),
        (
            1,
            "gh: You have exceeded a secondary rate limit. (HTTP 403)",
            Trouble::Limited,
        ),
        (1, "error connecting to api.github.com", Trouble::Offline),
        (
            1,
            "Get \"https://api.github.com/\": dial tcp: lookup api.github.com: no such host",
            Trouble::Offline,
        ),
        (1, "gh: Bad Gateway (HTTP 502)", Trouble::Slow),
        (1, "unknown flag: --json", Trouble::Unreadable),
    ] {
        assert_eq!(trouble(Some(code), words), expected, "{words}");
    }
}

#[test]
fn text_of_strangers_becomes_one_short_line() {
    assert_eq!(short(" a\n b\u{202e}c\u{0}", 20), "a b c");
    let long = short(&"ä".repeat(200), 21);
    assert!(long.ends_with('…') && long.len() <= 24);
}
