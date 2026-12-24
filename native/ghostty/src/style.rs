//! The pinned v1.1 C interface defines a fixed, 16-byte GhosttyStyle.
//! Keep its layout local. Only plain Rust cell attributes cross the IPC.
use super::{CELL_BACKGROUND, CELL_FOREGROUND, Get, Raw, Rgb, read};
use anyhow::Result;
use std::ffi::c_int;
use togle_session::{CellStyle, ColorSource};

const CELL_STYLE: c_int = 2;
const CELL_STYLED: c_int = 8;

#[derive(Default)]
#[repr(C)]
struct GhosttyStyle {
    foreground: [u8; 4],
    background: [u8; 4],
    underline: [u8; 4],
    flags: u16,
    reserved: u16,
}

const _: () = assert!(std::mem::size_of::<GhosttyStyle>() == 16);

fn source(tag: [u8; 4], color: Rgb, default: Rgb) -> ColorSource {
    match tag[0] {
        1 => ColorSource::Palette(tag[1]),
        2 => ColorSource::Direct,
        _ if color != default => ColorSource::Direct,
        _ => ColorSource::Default,
    }
}

pub(super) unsafe fn attributes(
    get: Get,
    cells: Raw,
    fg: Rgb,
    bg: Rgb,
) -> Result<(Rgb, Rgb, CellStyle)> {
    // Ghostty also stores colored blanks directly in the cell. Background
    // is still meaningful on those cells even when there is no style.
    let background = unsafe { read(get, cells, CELL_BACKGROUND, Some(bg))? };
    let (foreground, style) = if unsafe { read::<bool>(get, cells, CELL_STYLED, None)? } {
        let foreground = unsafe { read(get, cells, CELL_FOREGROUND, Some(fg))? };
        let style = unsafe { read::<GhosttyStyle>(get, cells, CELL_STYLE, None)? };
        (foreground, style)
    } else {
        (fg, GhosttyStyle::default())
    };
    Ok((
        foreground,
        background,
        CellStyle {
            foreground: source(style.foreground, foreground, fg),
            background: source(style.background, background, bg),
            flags: style.flags,
        },
    ))
}
