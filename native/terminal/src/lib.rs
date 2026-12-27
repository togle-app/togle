use anyhow::{Context, Result};
use serde::Deserialize;
use std::path::Path;
pub use togle_native_ghostty::{Cell, Engine, Frame, Rgb, Terminal};

#[cfg(feature = "canvas")]
pub mod agent_setup;
#[cfg(feature = "canvas")]
pub mod ahead;
#[cfg(feature = "canvas")]
pub mod areas;
#[cfg(feature = "canvas")]
pub mod canvas;
#[cfg(feature = "canvas")]
pub mod keyboard;
#[cfg(feature = "canvas")]
pub mod lend;
#[cfg(feature = "canvas")]
pub mod mishap;
#[cfg(feature = "canvas")]
pub mod new_session;
#[cfg(feature = "canvas")]
pub mod pages;
#[cfg(feature = "canvas")]
pub mod port_help;
#[cfg(feature = "canvas")]
pub mod terminal_look;
#[cfg(feature = "canvas")]
pub mod theme;
#[cfg(feature = "canvas")]
pub mod ui;
#[cfg(feature = "canvas")]
pub mod view;

#[derive(Deserialize)]
pub struct Recording {
    pub cols: u16,
    pub rows: u16,
    pub play: Vec<(u64, String)>,
    #[serde(default)]
    pub answers: std::collections::BTreeMap<String, Vec<(u64, String)>>,
}

impl Recording {
    pub fn open(path: &Path) -> Result<Self> {
        let file = std::fs::File::open(path)?;
        Ok(serde_json::from_reader(std::io::BufReader::new(file))?)
    }

    pub fn parse(text: &str) -> Result<Self> {
        Ok(serde_json::from_str(text)?)
    }

    pub fn replay(&self, terminal: &mut Terminal, outcome: Option<&str>) -> Result<()> {
        for (_, bytes) in &self.play {
            terminal.write(bytes.as_bytes());
        }
        if let Some(outcome) = outcome {
            for (_, bytes) in self
                .answers
                .get(outcome)
                .context("Unknown replay outcome")?
            {
                terminal.write(bytes.as_bytes());
            }
        }
        Ok(())
    }
}
