//! The process that runs a speech library, and the wire between it and the
//! host. The host starts itself again for this with hidden arguments.
use super::catalog::Recipe;
use super::library::{self, Hint, Model, Said};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::io::{self, BufRead, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

/// The hidden action of the host program.
pub const ACTION: &str = "speech-worker";
/// Libraries may print on their own. Only lines that start with this count.
const MARK: char = '\u{1}';
/// Makes the worker give way to everything else on this computer.
const QUIET: &str = "quiet";
/// Two minutes and a bit of 16 kHz sound.
const MAX_SAMPLES: u32 = 16_000 * 130;
/// Loading a model from a slow disk.
const START: Duration = Duration::from_secs(120);

#[derive(Debug, Serialize, Deserialize)]
struct Question {
    samples: u32,
    language: String,
    words: String,
    quick: bool,
}

#[derive(Debug, Serialize, Deserialize)]
enum Answer {
    Ready,
    Said {
        text: String,
        sure: f32,
    },
    /// This clip failed. The model still works.
    Failed(String),
}

fn write_question(out: &mut impl Write, sound: &[f32], hint: &Hint<'_>) -> Result<()> {
    let question = serde_json::to_vec(&Question {
        samples: u32::try_from(sound.len())?,
        language: hint.language.into(),
        words: hint.words.into(),
        quick: hint.quick,
    })?;
    let mut bytes = Vec::with_capacity(4 + question.len() + sound.len() * 4);
    bytes.extend_from_slice(&u32::try_from(question.len())?.to_le_bytes());
    bytes.extend_from_slice(&question);
    for sample in sound {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    out.write_all(&bytes)?;
    out.flush()?;
    Ok(())
}

/// None once the host closed the pipe.
fn read_question(input: &mut impl Read) -> Result<Option<(Question, Vec<f32>)>> {
    let mut size = [0; 4];
    match input.read_exact(&mut size) {
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        result => result?,
    }
    let size = u32::from_le_bytes(size);
    ensure!(size <= 64 * 1024, "The question is too large");
    let mut question = vec![0; size as usize];
    input.read_exact(&mut question)?;
    let question: Question = serde_json::from_slice(&question)?;
    ensure!(question.samples <= MAX_SAMPLES, "The clip is too long");
    let mut bytes = vec![0; question.samples as usize * 4];
    input.read_exact(&mut bytes)?;
    let sound = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|sample| f32::from_le_bytes(*sample))
        .collect();
    Ok(Some((question, sound)))
}

fn say(out: &mut impl Write, answer: &Answer) -> Result<()> {
    writeln!(out, "{MARK}{}", serde_json::to_string(answer)?)?;
    out.flush()?;
    Ok(())
}

fn heard(line: &str) -> Option<Result<Answer>> {
    let answer = line.strip_prefix(MARK)?;
    Some(serde_json::from_str(answer).context("The speech engine sent an unreadable answer"))
}

fn serve(model: &mut dyn Model, input: &mut impl Read, out: &mut impl Write) -> Result<()> {
    say(out, &Answer::Ready)?;
    while let Some((question, sound)) = read_question(input)? {
        let hint = Hint {
            language: &question.language,
            words: &question.words,
            quick: question.quick,
        };
        let answer = match model.hear(&sound, &hint) {
            Ok(Said { text, sure }) => Answer::Said { text, sure },
            Err(error) => Answer::Failed(error.to_string()),
        };
        say(out, &answer)?;
    }
    Ok(())
}

/// Runs in the worker process until the host closes its pipe.
pub fn run(mut args: impl Iterator<Item = OsString>) -> Result<()> {
    let mut next = || {
        args.next()
            .context("The speech engine is missing an argument")
    };
    let kind = next()?;
    let recipe = Recipe {
        library: next()?.into(),
        backends: Some(PathBuf::from(next()?)).filter(|path| !path.as_os_str().is_empty()),
        model: next()?.into(),
        gpu: next()? == "gpu",
    };
    let quiet = args.next().is_some_and(|word| word == QUIET);
    let cores = std::thread::available_parallelism().map_or(4, usize::from);
    let threads = if quiet {
        give_way();
        (cores / 4).clamp(1, 4)
    } else {
        cores.saturating_sub(2).clamp(2, 8)
    };
    let out = &mut io::stdout().lock();
    match library::open(kind.to_str().unwrap_or_default(), &recipe, threads) {
        Ok(mut model) => serve(model.as_mut(), &mut io::stdin().lock(), out),
        Err(error) => say(out, &Answer::Failed(format!("{error:#}"))),
    }
}

/// On Windows the host starts the process with a low priority instead.
fn give_way() {
    #[cfg(unix)]
    // SAFETY: It takes and returns a number.
    unsafe {
        libc::nice(10);
    }
}

/// A loaded model that answers one clip at a time.
pub trait Talk: Send {
    /// The outer error means that the engine is gone. The inner one is about
    /// this clip only.
    fn ask(&mut self, sound: &[f32], hint: &Hint<'_>, limit: Duration) -> Result<Result<Said>>;
}

pub struct Worker {
    child: Child,
    input: ChildStdin,
    answers: mpsc::Receiver<Result<Answer>>,
}

impl Worker {
    pub fn start(
        program: &std::path::Path,
        kind: &str,
        recipe: &Recipe,
        quiet: bool,
    ) -> Result<Self> {
        let folder = recipe.library.parent().context("The engine is missing")?;
        let mut command = Command::new(program);
        command
            .arg("-")
            .arg(ACTION)
            .arg(kind)
            .arg(&recipe.library)
            .arg(recipe.backends.as_deref().unwrap_or("".as_ref()))
            .arg(&recipe.model)
            .arg(if recipe.gpu { "gpu" } else { "cpu" })
            .args(quiet.then_some(QUIET))
            .current_dir(folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        // The graphics libraries look for their parts here first.
        let search = if cfg!(windows) {
            Some("PATH")
        } else if cfg!(target_os = "linux") {
            Some("LD_LIBRARY_PATH")
        } else {
            None
        };
        if let Some(name) = search {
            let before = std::env::var_os(name).unwrap_or_default();
            let folders = std::iter::once(folder.to_path_buf())
                .chain(std::env::split_paths(&before).filter(|path| !path.as_os_str().is_empty()));
            command.env(name, std::env::join_paths(folders)?);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // CREATE_NO_WINDOW, and BELOW_NORMAL_PRIORITY_CLASS
            command.creation_flags(0x0800_0000 | if quiet { 0x4000 } else { 0 });
        }
        let mut child = command
            .spawn()
            .context("Could not start the speech engine")?;
        let input = child
            .stdin
            .take()
            .context("The speech engine has no input")?;
        let output = child
            .stdout
            .take()
            .context("The speech engine has no output")?;
        let (send, answers) = mpsc::sync_channel(4);
        std::thread::Builder::new()
            .name(format!("togle-{kind}-answers"))
            .spawn(move || {
                for line in io::BufReader::new(output).split(b'\n') {
                    let Ok(line) = line else { return };
                    let line = String::from_utf8_lossy(&line);
                    if let Some(answer) = heard(line.trim_end())
                        && send.send(answer).is_err()
                    {
                        return;
                    }
                }
            })?;
        let mut worker = Self {
            child,
            input,
            answers,
        };
        match worker.answer(START)? {
            Answer::Ready => Ok(worker),
            Answer::Failed(reason) => anyhow::bail!(reason),
            Answer::Said { .. } => anyhow::bail!("The speech engine answered before it was asked"),
        }
    }

    fn answer(&mut self, limit: Duration) -> Result<Answer> {
        match self.answers.recv_timeout(limit) {
            Ok(answer) => answer,
            Err(RecvTimeoutError::Timeout) => {
                anyhow::bail!("Speech recognition stopped responding")
            }
            Err(RecvTimeoutError::Disconnected) => {
                let code = self.child.wait().ok().and_then(|status| status.code());
                anyhow::bail!(
                    "Speech recognition ended by itself{}",
                    code.map_or_else(String::new, |code| format!(" (code {code})"))
                )
            }
        }
    }
}

impl Talk for Worker {
    fn ask(&mut self, sound: &[f32], hint: &Hint<'_>, limit: Duration) -> Result<Result<Said>> {
        write_question(&mut self.input, sound, hint).context("Speech recognition ended")?;
        Ok(match self.answer(limit)? {
            Answer::Said { text, sure } => Ok(Said { text, sure }),
            Answer::Failed(reason) => Err(anyhow::anyhow!(reason)),
            Answer::Ready => anyhow::bail!("The speech engine started again"),
        })
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // A hung library cannot be interrupted any other way.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Echo;

    impl Model for Echo {
        fn hear(&mut self, sound: &[f32], hint: &Hint<'_>) -> Result<Said> {
            ensure!(!sound.is_empty(), "nothing to hear");
            Ok(Said {
                text: format!(
                    "{} {} {} {}",
                    sound[1], hint.language, hint.words, hint.quick
                ),
                sure: 0.5,
            })
        }
    }

    #[test]
    fn clips_and_answers_cross_the_pipe_past_a_librarys_own_output() -> Result<()> {
        let mut questions = Vec::new();
        let hint = Hint {
            language: "hr",
            words: "Kovač",
            quick: true,
        };
        write_question(&mut questions, &[0.25, -0.5], &hint)?;
        write_question(&mut questions, &[], &hint)?;
        let mut out = b"load_backend: loaded CUDA backend\n".to_vec();
        serve(&mut Echo, &mut questions.as_slice(), &mut out)?;
        let text = String::from_utf8(out)?;
        let answers: Vec<_> = text.lines().filter_map(heard).collect::<Result<_>>()?;
        assert!(matches!(answers[0], Answer::Ready));
        assert!(matches!(&answers[1], Answer::Said { text, sure }
            if text == "-0.5 hr Kovač true" && *sure == 0.5));
        assert!(matches!(&answers[2], Answer::Failed(why) if why == "nothing to hear"));
        assert_eq!(answers.len(), 3);
        Ok(())
    }

    #[test]
    fn a_cut_or_oversized_question_ends_the_worker() {
        let mut questions = Vec::new();
        let hint = Hint {
            language: "en",
            words: "",
            quick: false,
        };
        write_question(&mut questions, &[0.5; 8], &hint).unwrap();
        questions.truncate(questions.len() - 3);
        assert!(serve(&mut Echo, &mut questions.as_slice(), &mut Vec::new()).is_err());
        assert!(read_question(&mut [255_u8; 8].as_slice()).is_err());
    }
}
