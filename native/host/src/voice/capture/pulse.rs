//! Linux capture for Togle and Studio. Keep the stream on the requested source
//! when the default changes, and stop if that source disappears.
use anyhow::{Context as _, Result, bail, ensure};
use libpulse_binding::{
    context::{self, Context},
    def::BufferAttr,
    mainloop::standard::Mainloop,
    proplist::Proplist,
    sample::{Format, Spec},
    stream::{self, PeekResult, Stream},
    time::MicroSeconds,
};
use std::time::{Duration, Instant};

const LOST: &str = "The selected microphone disconnected.";
const TIMEOUT: Duration = Duration::from_secs(3);

fn poll(events: &mut Mainloop, last: Instant) -> Result<()> {
    ensure!(
        last.elapsed() < TIMEOUT,
        "Desktop audio stopped responding."
    );
    // Bound shutdown time even if the server goes silent during setup or capture.
    events.prepare(Some(MicroSeconds(20_000)))?;
    events.poll()?;
    events.dispatch()?;
    Ok(())
}

/// The caller owns the worker thread. No callback can outlive that thread.
/// Assemble complete frames across arbitrary server packet boundaries.
pub(super) fn record<const N: usize>(
    app: &str,
    source: &str,
    format: Format,
    running: impl Fn() -> bool,
    mut send: impl FnMut(&[u8; N]) -> Result<()>,
) -> Result<()> {
    let mut events = Mainloop::new().context(LOST)?;
    let mut client = Context::new(&events, app).context(LOST)?;
    client.connect(None, context::FlagSet::NOAUTOSPAWN, None)?;
    let mut last = Instant::now();
    while client.get_state() != context::State::Ready {
        if !running() {
            return Ok(());
        }
        ensure!(client.get_state().is_good(), LOST);
        poll(&mut events, last)?;
    }

    let spec = Spec {
        format,
        channels: 1,
        rate: 48_000,
    };
    let hop = spec.bytes_per_second() as u32 / 100;
    let buffer = BufferAttr {
        maxlength: 8 * hop,
        fragsize: hop,
        tlength: u32::MAX,
        prebuf: u32::MAX,
        minreq: u32::MAX,
    };
    let mut properties = Proplist::new().context(LOST)?;
    for name in ["node.dont-reconnect", "node.dont-fallback"] {
        properties
            .set_str(name, "true")
            .map_err(|_| anyhow::anyhow!(LOST))?;
    }
    let mut stream =
        Stream::new_with_proplist(&mut client, app, &spec, None, &mut properties).context(LOST)?;
    if !running() {
        return Ok(());
    }
    stream.connect_record(
        Some(source),
        Some(&buffer),
        stream::FlagSet::DONT_MOVE | stream::FlagSet::ADJUST_LATENCY,
    )?;

    let mut frame = [0; N];
    let mut filled = 0;
    while running() {
        poll(&mut events, last)?;
        ensure!(client.get_state() == context::State::Ready, LOST);
        match stream.get_state() {
            stream::State::Creating => continue,
            stream::State::Ready => {}
            _ => bail!(LOST),
        }
        ensure!(stream.get_device_name().as_deref() == Some(source), LOST);
        while running() && stream.readable_size().context(LOST)? > 0 {
            let packet = stream.peek()?;
            let (data, size) = match packet {
                PeekResult::Empty => break,
                PeekResult::Data(data) => (Some(data), data.len()),
                PeekResult::Hole(size) => (None, size),
            };
            // Pulse can report missing samples as a hole. Keep the timeline
            // intact with silence, without carrying over a previous sample.
            ensure!(size > 0 && size <= buffer.maxlength as usize, LOST);
            let mut offset = 0;
            while offset < size && running() {
                let count = (N - filled).min(size - offset);
                let target = &mut frame[filled..filled + count];
                if let Some(bytes) = data {
                    target.copy_from_slice(&bytes[offset..offset + count]);
                } else {
                    target.fill(0);
                }
                offset += count;
                filled += count;
                if filled == N {
                    send(&frame)?;
                    filled = 0;
                }
            }
            stream.discard()?;
            last = Instant::now();
        }
    }
    Ok(())
}
