//! A pretend Claude Code that only knows its account and what is left of it.
//! Compile with rustc. It has no provider, credentials or network. The files
//! in its account folder say what it answers, and it notes there how it was
//! asked.
use std::{
    env, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

fn main() -> io::Result<()> {
    let home = PathBuf::from(env::var_os("CLAUDE_CONFIG_DIR").expect("an account folder"));
    assert_eq!(home.canonicalize()?, env::current_dir()?.canonicalize()?);
    assert!(env::var_os("ANTHROPIC_API_KEY").is_none());
    let args: Vec<_> = env::args().skip(1).collect();
    let mut request = String::new();
    io::stdin().read_to_string(&mut request)?;
    note(&home, &format!("{}\n{request}", args.join(" ")))?;
    let mut out = io::stdout();
    if args == ["auth", "status", "--json"] {
        return out.write_all(&fs::read(home.join("status.json"))?);
    }
    if home.join("silent").exists() {
        std::thread::sleep(Duration::from_secs(60));
    }
    while home.join("endless").exists() {
        out.write_all(&[b'x'; 65536])?;
    }
    out.write_all(&fs::read(home.join("answer.jsonl"))?)
}

fn note(home: &Path, words: &str) -> io::Result<()> {
    let mut file = fs::File::options()
        .create(true)
        .append(true)
        .open(home.join("asked.txt"))?;
    file.write_all(words.as_bytes())
}
