//! Acquire only the requested display, named XComposite pixmap or board.
//! All X11 resources are owned by the worker's dedicated connection.
use crate::platform::{self, Monitor};
use gazchess_i18n::tr;
use x11rb::{
    connection::Connection,
    image::{Image, PixelLayout},
    protocol::{
        Event,
        composite::{ConnectionExt as _, Redirect},
        xproto::{ChangeWindowAttributesAux, ConnectionExt as _, EventMask},
    },
    rust_connection::RustConnection,
};

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct Region {
    pub x: usize,
    pub y: usize,
    pub side: usize,
}

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn area(w: usize, h: usize, requested: Option<Region>) -> Result<(usize, usize, usize, usize)> {
    match requested {
        Some(Region { x, y, side })
            if side > 0 && x.saturating_add(side) <= w && y.saturating_add(side) <= h =>
        {
            Ok((x, y, side, side))
        }
        None if w > 0 && h > 0 => Ok((0, 0, w, h)),
        _ => Err("sources.bounds".into()),
    }
}

pub struct Stream {
    display: RustConnection,
    drawable: u32,
    offset: (i32, i32),
    layout: PixelLayout,
    monitor: Monitor,
}

/// Window capture must never fall back to reading the corresponding rectangle
/// on the root. A named pixmap is bound to this mapped instance of the window.
fn window_pixmap(
    conn: &RustConnection,
    win: u32,
    monitor: Monitor,
) -> Result<(u32, (i32, i32), u32)> {
    let version = conn.composite_query_version(0, 4)?.reply()?;
    if version.major_version == 0 && version.minor_version < 2 {
        return Err("sources.unsupported".into());
    }
    // A named pixmap survives an unmap or a resize, but no longer receives
    // the window contents. Track transitions even if the same geometry has
    // returned by the time the next frame is requested.
    conn.change_window_attributes(
        win,
        &ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY),
    )?
    .check()?;
    let visual = conn.get_window_attributes(win)?.reply()?.visual;
    let pixmap = conn.generate_id()?;
    // A desktop compositor may already have redirected the window. Otherwise
    // request automatic redirection for this client only. Closing the X11
    // connection releases both our pixmap and any redirection we requested.
    if conn
        .composite_name_window_pixmap(win, pixmap)?
        .check()
        .is_err()
    {
        conn.composite_redirect_window(win, Redirect::AUTOMATIC)?
            .check()?;
        conn.composite_name_window_pixmap(win, pixmap)?.check()?;
    }
    let g = conn.get_geometry(pixmap)?.reply()?;
    let border = i32::from(conn.get_geometry(win)?.reply()?.border_width);
    if i32::from(g.width) != monitor.rect.width + 2 * border
        || i32::from(g.height) != monitor.rect.height + 2 * border
    {
        return Err("sources.window_changed".into());
    }
    Ok((pixmap, (border, border), visual))
}

fn invalidates_pixmap(event: Event, w: usize, h: usize, border: i32) -> bool {
    match event {
        Event::UnmapNotify(_) | Event::DestroyNotify(_) | Event::ReparentNotify(_) => true,
        Event::ConfigureNotify(e) => {
            (
                usize::from(e.width),
                usize::from(e.height),
                i32::from(e.border_width),
            ) != (w, h, border)
        }
        _ => false,
    }
}

impl Stream {
    pub fn start(monitor: Monitor) -> Result<Self> {
        let display = platform::connect()?;
        monitor.validate_on(&display)?;
        let screen = display
            .setup()
            .roots
            .get(u64::from(monitor.display) as usize)
            .filter(|s| s.root == monitor.root)
            .ok_or("sources.display_changed")?;
        let (drawable, offset, id) = if let Some(window) = monitor.xid() {
            window_pixmap(&display, window, monitor).map_err(|_| "sources.unsupported")?
        } else {
            (screen.root, monitor.origin(), screen.root_visual)
        };
        let visual = screen
            .allowed_depths
            .iter()
            .flat_map(|d| d.visuals.iter())
            .find(|v| v.visual_id == id)
            .ok_or(tr("notice.format"))?;
        let layout = PixelLayout::from_visual_type(*visual)?;
        monitor.validate_on(&display)?;
        Ok(Self {
            display,
            drawable,
            offset,
            layout,
            monitor,
        })
    }

    pub fn monitor(&self) -> Monitor {
        self.monitor
    }

    pub fn covered(&self, area: Region) -> bool {
        self.monitor
            .covered(&self.display, area.x, area.y, area.side)
            && self.monitor.validate_on(&self.display).is_ok()
    }

    pub fn next(&mut self, requested: Option<Region>) -> Result<Option<Vec<u8>>> {
        self.monitor.validate_on(&self.display)?;
        let (x, y, w, h) = area(self.monitor.width(), self.monitor.height(), requested)?;
        let left = i16::try_from(self.offset.0 + i32::try_from(x)?)?;
        let top = i16::try_from(self.offset.1 + i32::try_from(y)?)?;
        let (image, _) = Image::get(
            &self.display,
            self.drawable,
            left,
            top,
            w.try_into()?,
            h.try_into()?,
        )?;
        if self.monitor.is_window() {
            while let Some(event) = self.display.poll_for_event()? {
                if invalidates_pixmap(
                    event,
                    self.monitor.width(),
                    self.monitor.height(),
                    self.offset.0,
                ) {
                    return Err("sources.window_changed".into());
                }
            }
        }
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

pub fn preview(monitor: Monitor) -> std::result::Result<(Monitor, Vec<u8>), String> {
    let mut stream = Stream::start(monitor).map_err(|why| why.to_string())?;
    let mut pixels = stream
        .next(None)
        .map_err(|why| why.to_string())?
        .ok_or("sources.timeout")?;
    let monitor = stream.monitor();
    monitor.mask_widget(&mut pixels);
    Ok((monitor, pixels))
}

#[cfg(test)]
mod tests {
    use super::{Event, Region, area, invalidates_pixmap};
    use x11rb::protocol::xproto::ConfigureNotifyEvent;
    #[test]
    fn a_replaced_pixmap_is_rejected_even_when_geometry_is_restored() {
        let moved = ConfigureNotifyEvent {
            x: 120,
            y: 120,
            width: 256,
            height: 256,
            ..Default::default()
        };
        assert!(!invalidates_pixmap(
            Event::ConfigureNotify(moved),
            256,
            256,
            0
        ));
        assert!(invalidates_pixmap(
            Event::ConfigureNotify(moved),
            257,
            256,
            0
        ));
        assert!(invalidates_pixmap(
            Event::UnmapNotify(Default::default()),
            256,
            256,
            0
        ));
    }

    #[test]
    fn rejects_offscreen_or_overflowing_crop_instead_of_reading_the_root() {
        let r = Region {
            x: 200,
            y: 0,
            side: 600,
        };
        assert_eq!(area(800, 600, Some(r)).unwrap(), (200, 0, 600, 600));
        for bad in [
            Region { x: 201, ..r },
            Region { y: usize::MAX, ..r },
            Region { side: 0, ..r },
        ] {
            assert!(area(800, 600, Some(bad)).is_err());
        }
    }
}
