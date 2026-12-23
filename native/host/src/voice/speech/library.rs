//! whisper.cpp's C functions (release b5454). Only the worker process loads
//! these libraries, so a crash in them never takes the host down.
use super::catalog::Recipe;
use anyhow::{Context, Result, ensure};
use libloading::Library;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::Path;
use std::ptr::null;

type Handle = *mut c_void;

/// What one of the libraries heard. `sure` is the mean probability of its
/// words, from 0 to 1.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Said {
    pub text: String,
    pub sure: f32,
}

/// How a clip should be heard.
pub struct Hint<'a> {
    pub language: &'a str,
    /// Names and terms to spell right.
    pub words: &'a str,
    /// A live caption: the faster search is good enough.
    pub quick: bool,
}

pub trait Model {
    /// `sound` is 16 kHz mono.
    fn hear(&mut self, sound: &[f32], hint: &Hint<'_>) -> Result<Said>;
}

pub fn open(kind: &str, recipe: &Recipe, threads: usize) -> Result<Box<dyn Model>> {
    if let Some(backends) = &recipe.backends {
        load_backends(backends)?;
    }
    let library = unsafe { load(&recipe.library)? };
    let model = c_path(&recipe.model)?;
    let threads = c_int::try_from(threads)?;
    Ok(match kind {
        "parakeet" => Box::new(unsafe { Parakeet::open(library, &model, recipe.gpu)? }),
        "whisper" => Box::new(unsafe { Whisper::open(library, &model, recipe.gpu, threads)? }),
        _ => anyhow::bail!("Unknown recognizer"),
    })
}

/// The libraries find each other in their own folder.
unsafe fn load(path: &Path) -> Result<Library> {
    let name = || format!("Could not load {}", path.display());
    #[cfg(windows)]
    {
        use libloading::os::windows::{LOAD_WITH_ALTERED_SEARCH_PATH, Library};
        let library = unsafe { Library::load_with_flags(path, LOAD_WITH_ALTERED_SEARCH_PATH) };
        Ok(library.with_context(name)?.into())
    }
    #[cfg(not(windows))]
    unsafe {
        Library::new(path).with_context(name)
    }
}

/// The speech libraries register no compute backends themselves. Without
/// them, loading a model ends the process.
fn load_backends(path: &Path) -> Result<()> {
    let folder = c_path(path.parent().context("The engine folder is missing")?)?;
    unsafe {
        let library = load(path)?;
        let register: libloading::Symbol<'_, unsafe extern "C" fn(*const c_char)> =
            library.get(b"ggml_backend_load_all_from_path\0")?;
        register(folder.as_ptr());
        // The backends stay registered for the life of the process.
        std::mem::forget(library);
    }
    Ok(())
}

fn c_path(path: &Path) -> Result<CString> {
    let text = path.to_str().context("Use a Unicode speech folder")?;
    Ok(CString::new(text)?)
}

/// Copies one function out of the library. The library stays loaded for as
/// long as the model that holds it.
macro_rules! function {
    ($library:expr, $name:literal) => {
        *$library.get(concat!($name, "\0").as_bytes())?
    };
}

unsafe fn text_of(pointer: *const c_char) -> String {
    if pointer.is_null() {
        return String::new();
    }
    unsafe { CStr::from_ptr(pointer) }
        .to_string_lossy()
        .into_owned()
}

type Count = unsafe extern "C" fn(Handle) -> c_int;
type CountIn = unsafe extern "C" fn(Handle, c_int) -> c_int;
type TextOf = unsafe extern "C" fn(Handle, c_int) -> *const c_char;
type TokenP = unsafe extern "C" fn(Handle, c_int, c_int) -> f32;

#[repr(C)]
#[derive(Clone, Copy)]
struct ParakeetContext {
    use_gpu: bool,
    gpu_device: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ParakeetParams {
    strategy: c_int,
    n_threads: c_int,
    offset_ms: c_int,
    duration_ms: c_int,
    no_context: bool,
    audio_ctx: c_int,
    /// Five callbacks, each with its own data pointer.
    callbacks: [*const c_void; 10],
}

struct Parakeet {
    context: Handle,
    params: ParakeetParams,
    full: unsafe extern "C" fn(Handle, ParakeetParams, *const f32, c_int) -> c_int,
    segments: Count,
    text: TextOf,
    tokens: CountIn,
    token_p: TokenP,
    _library: Library,
}

impl Parakeet {
    unsafe fn open(library: Library, model: &CStr, gpu: bool) -> Result<Self> {
        type Init = unsafe extern "C" fn(*const c_char, ParakeetContext) -> Handle;
        type Defaults = unsafe extern "C" fn(c_int) -> ParakeetParams;
        unsafe {
            let init: Init = function!(library, "parakeet_init_from_file_with_params");
            let defaults: Defaults = function!(library, "parakeet_full_default_params");
            let context = init(
                model.as_ptr(),
                ParakeetContext {
                    use_gpu: gpu,
                    gpu_device: 0,
                },
            );
            ensure!(!context.is_null(), "Could not load the Parakeet model");
            let mut params = defaults(0);
            params.n_threads = 4;
            params.no_context = true;
            Ok(Self {
                context,
                params,
                full: function!(library, "parakeet_full"),
                segments: function!(library, "parakeet_full_n_segments"),
                text: function!(library, "parakeet_full_get_segment_text"),
                tokens: function!(library, "parakeet_full_n_tokens"),
                token_p: function!(library, "parakeet_full_get_token_p"),
                _library: library,
            })
        }
    }
}

impl Model for Parakeet {
    fn hear(&mut self, sound: &[f32], _: &Hint<'_>) -> Result<Said> {
        let samples = c_int::try_from(sound.len())?;
        unsafe {
            let status = (self.full)(self.context, self.params, sound.as_ptr(), samples);
            ensure!(status == 0, "Parakeet failed ({status})");
            let mut said = Said::default();
            let mut tokens = 0_u32;
            for segment in 0..(self.segments)(self.context) {
                said.text
                    .push_str(&text_of((self.text)(self.context, segment)));
                for token in 0..(self.tokens)(self.context, segment) {
                    said.sure += (self.token_p)(self.context, segment, token);
                    tokens += 1;
                }
            }
            if tokens > 0 {
                said.sure /= tokens as f32;
            }
            Ok(said)
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct WhisperContext {
    use_gpu: bool,
    flash_attn: bool,
    gpu_device: c_int,
    dtw_token_timestamps: bool,
    dtw_aheads_preset: c_int,
    dtw_n_top: c_int,
    dtw_aheads_n: usize,
    dtw_aheads: *const c_void,
    dtw_mem_size: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct WhisperParams {
    strategy: c_int,
    n_threads: c_int,
    n_max_text_ctx: c_int,
    offset_ms: c_int,
    duration_ms: c_int,
    translate: bool,
    no_context: bool,
    no_timestamps: bool,
    single_segment: bool,
    print_special: bool,
    print_progress: bool,
    print_realtime: bool,
    print_timestamps: bool,
    token_timestamps: bool,
    thold_pt: f32,
    thold_ptsum: f32,
    max_len: c_int,
    split_on_word: bool,
    max_tokens: c_int,
    debug_mode: bool,
    audio_ctx: c_int,
    tdrz_enable: bool,
    suppress_regex: *const c_char,
    initial_prompt: *const c_char,
    carry_initial_prompt: bool,
    prompt_tokens: *const c_void,
    prompt_n_tokens: c_int,
    language: *const c_char,
    detect_language: bool,
    suppress_blank: bool,
    suppress_nst: bool,
    temperature: f32,
    max_initial_ts: f32,
    length_penalty: f32,
    temperature_inc: f32,
    entropy_thold: f32,
    logprob_thold: f32,
    no_speech_thold: f32,
    greedy_best_of: c_int,
    beam_size: c_int,
    beam_patience: f32,
    /// Five callbacks, each with its own data pointer.
    callbacks: [*const c_void; 10],
    grammar_rules: *const c_void,
    n_grammar_rules: usize,
    i_start_rule: usize,
    grammar_penalty: f32,
    vad: bool,
    vad_model_path: *const c_char,
    vad_threshold: f32,
    vad_min_speech_ms: c_int,
    vad_min_silence_ms: c_int,
    vad_max_speech_s: f32,
    vad_speech_pad_ms: c_int,
    vad_samples_overlap: f32,
}

struct Whisper {
    context: Handle,
    quick: WhisperParams,
    thorough: WhisperParams,
    end: c_int,
    full: unsafe extern "C" fn(Handle, WhisperParams, *const f32, c_int) -> c_int,
    segments: Count,
    text: TextOf,
    no_speech: unsafe extern "C" fn(Handle, c_int) -> f32,
    tokens: CountIn,
    token_id: unsafe extern "C" fn(Handle, c_int, c_int) -> c_int,
    token_p: TokenP,
    _library: Library,
}

/// Whisper marks a part as probably not speech, and is not confident about
/// it: the rule OpenAI's own transcription uses to skip silence.
const NO_SPEECH: f32 = 0.6;
const UNSURE: f32 = -1.0;

impl Whisper {
    unsafe fn open(library: Library, model: &CStr, gpu: bool, threads: c_int) -> Result<Self> {
        type Init = unsafe extern "C" fn(*const c_char, WhisperContext) -> Handle;
        unsafe {
            let context_defaults: unsafe extern "C" fn() -> WhisperContext =
                function!(library, "whisper_context_default_params");
            let init: Init = function!(library, "whisper_init_from_file_with_params");
            let defaults: unsafe extern "C" fn(c_int) -> WhisperParams =
                function!(library, "whisper_full_default_params");
            let token_eot: Count = function!(library, "whisper_token_eot");
            let mut wanted = context_defaults();
            wanted.use_gpu = gpu;
            wanted.flash_attn = true;
            let context = init(model.as_ptr(), wanted);
            ensure!(!context.is_null(), "Could not load the Whisper model");
            // The settings of whisper.cpp's own server, so both editions of
            // Togle hear the same words.
            let set_up = |strategy| WhisperParams {
                n_threads: threads,
                print_realtime: false,
                print_progress: false,
                print_special: false,
                print_timestamps: false,
                thold_pt: 0.01,
                max_len: 60,
                no_context: true,
                no_timestamps: false,
                token_timestamps: true,
                temperature: 0.0,
                temperature_inc: 0.2,
                entropy_thold: 2.4,
                logprob_thold: -1.0,
                no_speech_thold: NO_SPEECH,
                greedy_best_of: 2,
                beam_size: 5,
                beam_patience: -1.0,
                callbacks: [null(); 10],
                ..defaults(strategy)
            };
            Ok(Self {
                context,
                quick: set_up(0),
                thorough: set_up(1),
                end: token_eot(context),
                full: function!(library, "whisper_full"),
                segments: function!(library, "whisper_full_n_segments"),
                text: function!(library, "whisper_full_get_segment_text"),
                no_speech: function!(library, "whisper_full_get_segment_no_speech_prob"),
                tokens: function!(library, "whisper_full_n_tokens"),
                token_id: function!(library, "whisper_full_get_token_id"),
                token_p: function!(library, "whisper_full_get_token_p"),
                _library: library,
            })
        }
    }
}

impl Model for Whisper {
    fn hear(&mut self, sound: &[f32], hint: &Hint<'_>) -> Result<Said> {
        let samples = c_int::try_from(sound.len())?;
        let language = CString::new(hint.language)?;
        let words = CString::new(hint.words)?;
        let mut params = if hint.quick {
            self.quick
        } else {
            self.thorough
        };
        params.language = language.as_ptr();
        params.initial_prompt = if hint.words.is_empty() {
            null()
        } else {
            words.as_ptr()
        };
        // Its own server reads 16-bit files. The same rounding here keeps the
        // search on a noisy line the same.
        let sound: Vec<f32> = sound
            .iter()
            .map(|sample| {
                let sample = sample.clamp(-1.0, 1.0);
                let scale = if sample < 0.0 { 32_768.0 } else { 32_767.0 };
                (sample * scale).round() / 32_768.0
            })
            .collect();
        unsafe {
            let status = (self.full)(self.context, params, sound.as_ptr(), samples);
            ensure!(status == 0, "Whisper failed ({status})");
            let mut said = Said {
                text: String::new(),
                sure: 1.0,
            };
            for segment in 0..(self.segments)(self.context) {
                let count = (self.tokens)(self.context, segment);
                let sum: f32 = (0..count)
                    .filter(|token| (self.token_id)(self.context, segment, *token) < self.end)
                    .map(|token| (self.token_p)(self.context, segment, token).max(1e-10).ln())
                    .sum();
                let mean = if count > 0 { sum / count as f32 } else { 0.0 };
                if (self.no_speech)(self.context, segment) > NO_SPEECH && mean < UNSURE {
                    continue;
                }
                // Parts are joined as they are: one can end in the middle of
                // a word.
                said.text
                    .push_str(&text_of((self.text)(self.context, segment)));
            }
            Ok(said)
        }
    }
}
