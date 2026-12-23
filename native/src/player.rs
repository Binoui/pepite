use std::sync::{Arc, mpsc};

use async_channel::{Receiver, Sender, bounded};
use gpui::RenderImage;
use rsmpv::render::{RenderContext, SwPixelFormat};
use rsmpv::{Event, Format, Mpv, PropertyData};

pub enum Command {
    Seek(f64),
    Toggle,
    Preview { start: f64, end: f64 },
    Pause,
}

#[derive(Clone)]
pub struct Frame {
    pub pixels: Arc<RenderImage>,
    pub position: f64,
    pub duration: Option<f64>,
    pub paused: bool,
    seek_id: u64,
}

pub struct Player {
    commands: mpsc::Sender<(u64, Command)>,
    seek_id: u64,
    target: f64,
    wake: Sender<()>,
}

impl Player {
    pub fn position(&self, frame: &Frame) -> f64 {
        if frame.seek_id == self.seek_id { frame.position } else { self.target }
    }

    pub fn send(&mut self, command: Command) {
        if let Command::Seek(at) | Command::Preview { start: at, .. } = command {
            self.seek_id += 1;
            self.target = at;
        }
        let _ = self.commands.send((self.seek_id, command));
        let _ = self.wake.try_send(());
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.wake.close();
    }
}

pub fn open(url: String, start: f64) -> (Player, Receiver<Result<Frame, String>>) {
    let (wake, ready) = bounded(1);
    let (commands, input) = mpsc::channel();
    let (updates, frames) = bounded(1);
    let player = Player { commands, wake: wake.clone(), seek_id: 0, target: start };
    std::thread::spawn(move || {
        if let Err(error) = play(&url, start, wake, ready, input, &updates) {
            let _ = updates.force_send(Err(error.to_string()));
        }
    });
    (player, frames)
}

#[derive(Default)]
struct Playback {
    duration: Option<f64>,
    seek_id: u64,
    preview_end: Option<f64>,
    paused_seek: Option<f64>,
}

impl Playback {
    fn apply(
        &mut self,
        mut paused: bool,
        commands: impl IntoIterator<Item = (u64, Command)>,
    ) -> (bool, Option<f64>) {
        let mut seek = None;
        for (id, command) in commands {
            self.seek_id = id;
            match command {
                Command::Toggle => paused = !paused,
                Command::Pause => paused = true,
                Command::Seek(at) => {
                    seek = Some(at);
                    self.preview_end = None;
                    paused = true;
                }
                Command::Preview { start, end } => {
                    seek = Some(start);
                    self.preview_end = Some(end);
                    paused = false;
                }
            }
        }
        self.paused_seek = if paused { seek.or(self.paused_seek) } else { None };
        (paused, seek)
    }

    fn frame(&self, buffer: image::RgbaImage, reported: f64, paused: bool) -> Frame {
        let position = self.paused_seek.unwrap_or(reported);
        Frame {
            pixels: into_render_image(buffer),
            position,
            duration: self.duration,
            paused,
            seek_id: self.seek_id,
        }
    }
}

fn play(
    url: &str,
    start: f64,
    wake: Sender<()>,
    ready: Receiver<()>,
    commands: mpsc::Receiver<(u64, Command)>,
    updates: &Sender<Result<Frame, String>>,
) -> rsmpv::Result<()> {
    let mpv = Mpv::builder()?
        .set_property("config", "no")?
        .set_property("load-scripts", "no")?
        .set_property("ytdl", "no")?
        .set_property("osc", "no")?
        .set_property("vo", "libmpv")?
        .set_property("keep-open", "yes")?
        .set_property("pause", true)?
        .set_property("start", start.to_string())?
        .build()?;
    if url.starts_with("edl://") {
        mpv.set_property("af", "lavfi=[aresample=async=1:min_hard_comp=0.01]")?;
    }
    let mut render = RenderContext::new_software(&mpv)?;
    let notify = move || {
        let _ = wake.try_send(());
    };
    mpv.set_wakeup_callback(notify.clone());
    render.set_update_callback(notify);
    mpv.observe_property(0, "pause", Format::None)?;
    mpv.observe_property(1, "eof-reached", Format::Flag)?;
    mpv.command(&["loadfile", url])?;

    let mut playback = Playback::default();
    let mut loaded = false;
    let mut on_end = None;
    let mut last: Option<Frame> = None;
    while ready.recv_blocking().is_ok() && !ready.is_closed() && !updates.is_closed() {
        let mut restarted = false;
        while let Some(event) = mpv.poll_event() {
            match event {
                Event::FileLoaded => {
                    loaded = true;
                    playback.duration = mpv.get_property("duration").ok();
                }
                Event::PlaybackRestart => restarted = true,
                Event::EndFile { error: Some(error), .. } => return Err(error),
                Event::Shutdown => return Ok(()),
                Event::PropertyChange { userdata: 1, data: PropertyData::Flag(true), .. } => {
                    // Clearing mpv's end limit leaves it at EOF until the next seek.
                    on_end = playback.preview_end.take().map(|t| (playback.seek_id, Command::Seek(t)));
                }
                _ => {}
            }
        }
        if !loaded {
            continue;
        }

        let was_paused = mpv.get_property::<bool>("pause")?;
        // PlaybackRestart signals that mpv has finished the seek.
        let mut changed = false;
        if render.update() || (restarted && last.is_none()) {
            let info = render.next_frame_info()?;
            let fresh = restarted || (last.is_some() && info.present && !info.redraw);
            let position = fresh.then(|| mpv.get_property("time-pos")).transpose()?;
            let buffer = draw(&mut render)?;
            if let Some(position) = position {
                last = Some(playback.frame(buffer, position, was_paused));
                changed = true;
            }
        }
        if let Some(frame) = &mut last
            && (changed || frame.paused != was_paused)
        {
            frame.paused = was_paused;
            let _ = updates.force_send(Ok(frame.clone()));
        }

        let batch = on_end.take().into_iter().chain(commands.try_iter());
        let (paused, seek) = playback.apply(was_paused, batch);
        if let Some(at) = seek {
            let end = playback.preview_end.map_or_else(|| "none".into(), |end| end.to_string());
            mpv.set_property("end", end)?;
            mpv.command(&["seek", &at.to_string(), "absolute+exact"])?;
            last = None;
        }
        if paused != was_paused {
            mpv.set_property("pause", paused)?;
        }
    }
    Ok(())
}

fn draw(render: &mut RenderContext<&Mpv>) -> rsmpv::Result<image::RgbaImage> {
    const WIDTH: u32 = 960;
    const HEIGHT: u32 = 540;
    let mut pixels = image::RgbaImage::new(WIDTH, HEIGHT);
    render.render_software(
        WIDTH as i32,
        HEIGHT as i32,
        SwPixelFormat::Bgr0,
        WIDTH as usize * 4,
        &mut pixels,
    )?;
    Ok(pixels)
}

fn into_render_image(mut pixels: image::RgbaImage) -> Arc<RenderImage> {
    // GPUI takes BGRA. mpv leaves the last byte of Bgr0 undefined.
    for alpha in pixels.as_mut().iter_mut().skip(3).step_by(4) {
        *alpha = 255;
    }
    Arc::new(RenderImage::new([image::Frame::new(pixels)]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paused_seek_survives_late_frames_until_playback_resumes() {
        let mut playback = Playback::default();
        let pixels = || image::RgbaImage::new(1, 1);

        playback.apply(true, [(1, Command::Seek(1.))]);
        playback.apply(true, [(2, Command::Seek(2.))]);
        let late = playback.frame(pixels(), 1., true);
        assert_eq!((late.seek_id, late.position), (2, 2.));
        playback.apply(true, []);
        assert_eq!(playback.frame(pixels(), 1., true).position + 10., 12.);

        playback.apply(true, [(2, Command::Toggle)]);
        assert_eq!(playback.frame(pixels(), 4., false).position, 4.);
        playback.apply(false, [(2, Command::Pause)]);
        assert_eq!(playback.frame(pixels(), 4.5, true).position, 4.5);

        playback.apply(true, [(3, Command::Seek(12.))]);
        playback.apply(true, [(4, Command::Preview { start: 2., end: 12. })]);
        assert_eq!(playback.frame(pixels(), 2.5, false).position, 2.5);
        playback.apply(false, [(4, Command::Seek(12.))]);
        assert_eq!(playback.frame(pixels(), 11.9, true).position, 12.);

        playback.apply(true, [(5, Command::Seek(3.)), (5, Command::Toggle)]);
        assert_eq!(playback.frame(pixels(), 3.5, false).position, 3.5);
    }
}
