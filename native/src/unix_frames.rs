//! Acquire only the requested monitor or board. Stream lives on the capture
//! worker; no platform window or UI handle is transferred to that thread.
use crate::platform::Monitor;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct Region {
    pub x: usize,
    pub y: usize,
    pub side: usize,
}

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn area(monitor: Monitor, requested: Option<Region>) -> Result<(usize, usize, usize, usize)> {
    let (w, h) = (monitor.width(), monitor.height());
    let rect = match requested {
        Some(Region { x, y, side })
            if side > 0 && x.saturating_add(side) <= w && y.saturating_add(side) <= h =>
        {
            (x, y, side, side)
        }
        None if w > 0 && h > 0 => (0, 0, w, h),
        _ => return Err("Проверь границы доски и разрешение экрана.".into()),
    };
    Ok(rect)
}

pub use backend::Stream;

#[cfg(target_os = "linux")]
mod backend {
    use super::*;
    use x11rb::{
        connection::Connection,
        image::{Image, PixelLayout},
        protocol::{randr::ConnectionExt as _, xproto::ConnectionExt as _},
        rust_connection::RustConnection,
    };

    pub struct Stream {
        display: RustConnection,
        root: u32,
        root_size: (u16, u16),
        layout: PixelLayout,
        monitor: Monitor,
        check_randr: bool,
    }
    impl Stream {
        pub fn start(monitor: Monitor) -> Result<Self> {
            if std::env::var("XDG_SESSION_TYPE").is_ok_and(|s| s.eq_ignore_ascii_case("wayland")) {
                return Err(
                    "Для захвата войди в сеанс X11. Ручной разбор доступен в XWayland.".into(),
                );
            }
            let (display, _) = x11rb::connect(None)?;
            let index = u64::from(monitor.display) as usize;
            let screen = display
                .setup()
                .roots
                .get(index)
                .ok_or("Нет выбранного экрана X11.")?;
            let visual = screen
                .allowed_depths
                .iter()
                .flat_map(|d| d.visuals.iter())
                .find(|v| v.visual_id == screen.root_visual)
                .ok_or("Недоступен формат изображения X11.")?;
            let layout = PixelLayout::from_visual_type(*visual)?;
            let root = screen.root;
            let root_size = (screen.width_in_pixels, screen.height_in_pixels);
            let check_randr = display
                .randr_get_monitors(root, true)
                .ok()
                .and_then(|c| c.reply().ok())
                .is_some_and(|r| !r.monitors.is_empty());
            Ok(Self {
                display,
                root,
                root_size,
                layout,
                monitor,
                check_randr,
            })
        }

        fn unchanged(&self) -> Result<bool> {
            if self.check_randr {
                let target = self.monitor.rect;
                let screens = self.display.randr_get_monitors(self.root, true)?.reply()?;
                Ok(screens.monitors.iter().any(|m| {
                    target.x == i32::from(m.x)
                        && target.y == i32::from(m.y)
                        && target.width == i32::from(m.width)
                        && target.height == i32::from(m.height)
                }))
            } else {
                let current = self.display.get_geometry(self.root)?.reply()?;
                Ok((current.width, current.height) == self.root_size)
            }
        }

        pub fn next(&mut self, requested: Option<Region>) -> Result<Option<Vec<u8>>> {
            if !self.unchanged()? {
                return Err("Изменились параметры экрана. Повтори поиск.".into());
            }
            let (x, y, w, h) = area(self.monitor, requested)?;
            let left = i16::try_from(self.monitor.rect.x + i32::try_from(x)?)?;
            let top = i16::try_from(self.monitor.rect.y + i32::try_from(y)?)?;
            let (image, _) = Image::get(
                &self.display,
                self.root,
                left,
                top,
                w.try_into()?,
                h.try_into()?,
            )?;
            let mut rgba = Vec::with_capacity(w * h * 4);
            for row in 0..image.height() {
                for col in 0..image.width() {
                    let (r, g, b) = self.layout.decode(image.get_pixel(col, row));
                    rgba.extend_from_slice(&[(r >> 8) as u8, (g >> 8) as u8, (b >> 8) as u8, 255]);
                }
            }
            Ok(Some(rgba))
        }
    }
}

#[cfg(target_os = "macos")]
mod backend {
    use super::*;
    use std::{sync::mpsc::RecvTimeoutError, time::Duration};
    use xcap::{CaptureRegion, FrameReceiver, OutputSize, VideoRecorder, VideoRecorderOptions};

    struct Session {
        recorder: VideoRecorder,
        frames: FrameReceiver,
        requested: Option<Region>,
    }
    impl Drop for Session {
        fn drop(&mut self) {
            let _ = self.recorder.stop();
        }
    }

    pub struct Stream {
        monitor: Monitor,
        display: xcap::Monitor,
        session: Option<Session>,
    }
    impl Stream {
        pub fn start(monitor: Monitor) -> Result<Self> {
            let id = u32::try_from(u64::from(monitor.display))?;
            let display = xcap::Monitor::all()?
                .into_iter()
                .find(|m| m.id().ok() == Some(id))
                .ok_or("Не найден выбранный монитор.")?;
            Ok(Self {
                monitor,
                display,
                session: None,
            })
        }

        pub fn next(&mut self, requested: Option<Region>) -> Result<Option<Vec<u8>>> {
            let (x, y, w, h) = area(self.monitor, requested)?;
            if self.display.width()? as usize != self.monitor.width()
                || self.display.height()? as usize != self.monitor.height()
            {
                return Err("Изменились параметры экрана. Повтори поиск.".into());
            }
            if self
                .session
                .as_ref()
                .is_none_or(|s| s.requested != requested)
            {
                self.session = None;
                // The trainer shares the process with the widget, so leave
                // windows visible to ScreenCaptureKit and mask just the widget.
                let mut options = VideoRecorderOptions::default()
                    .fps(10)
                    .captures_cursor(false)
                    .excludes_own_windows(false)
                    .output_size(OutputSize::Logical)
                    .channel_capacity(1);
                if requested.is_some() {
                    options = options.region(CaptureRegion {
                        x: x as u32,
                        y: y as u32,
                        width: w as u32,
                        height: h as u32,
                    });
                }
                let (recorder, frames) = self
                    .display
                    .video_recorder_with_options(options)
                    .map_err(|e| {
                        format!("Разреши GazChess запись экрана в настройках macOS. {e}")
                    })?;
                recorder.start()?;
                self.session = Some(Session {
                    recorder,
                    frames,
                    requested,
                });
            }
            let session = self
                .session
                .as_ref()
                .ok_or("Нет кадров ScreenCaptureKit.")?;
            let frame = match session.frames.recv_timeout(Duration::from_millis(150)) {
                Ok(frame) => frame,
                Err(RecvTimeoutError::Timeout) => return Ok(None),
                Err(RecvTimeoutError::Disconnected) => {
                    return Err("Поток ScreenCaptureKit прерван.".into());
                }
            };
            let (width, height) = (frame.width, frame.height);
            if width as usize == w && height as usize == h && frame.raw.len() == w * h * 4 {
                return Ok(Some(frame.raw));
            }
            // Some macOS displays return native Retina resolution even when
            // the compositor was asked for logical points.
            let native =
                image::RgbaImage::from_raw(width, height, frame.raw).ok_or("Повреждён кадр.")?;
            Ok(Some(
                image::imageops::resize(
                    &native,
                    w as u32,
                    h as u32,
                    image::imageops::FilterType::Triangle,
                )
                .into_raw(),
            ))
        }
    }
}
