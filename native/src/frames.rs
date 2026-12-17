//! One D3D11 device and staging texture per capture worker. No audio or disk recording.
use crate::platform::Monitor;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use windows::{
    Foundation::TypedEventHandler,
    Graphics::{
        Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession},
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
    },
    Win32::{
        Foundation::{E_FAIL, HMODULE, HWND},
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_HARDWARE,
            Direct3D11::*,
            Dxgi::{Common::DXGI_FORMAT_B8G8R8A8_UNORM, IDXGIDevice},
            Gdi::HMONITOR,
        },
        System::WinRT::{
            Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
            Graphics::Capture::IGraphicsCaptureItemInterop,
            RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize,
        },
    },
    core::{Error, Interface, factory},
};

// Keep source keys intact for the UI, including after a locale switch.
// Native Windows errors retain their diagnostic text and HRESULT.
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct Region {
    pub x: usize,
    pub y: usize,
    pub side: usize,
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe {
            RoUninitialize();
        }
    }
}
pub struct Stream {
    session: GraphicsCaptureSession,
    pool: Direct3D11CaptureFramePool,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    staging: Option<(usize, usize, ID3D11Texture2D)>,
    monitor: Monitor,
    item: GraphicsCaptureItem,
    closed: Arc<AtomicBool>,
    token: i64,
    _apartment: Apartment,
}

impl Stream {
    // Must be created and dropped on the same worker thread.
    pub fn start(mut monitor: Monitor) -> Result<Self> {
        monitor.validate()?;
        unsafe {
            RoInitialize(RO_INIT_MULTITHREADED)?;
            let apartment = Apartment;
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let device = device.ok_or(Error::from(E_FAIL))?;
            let context = context.ok_or(Error::from(E_FAIL))?;
            let winrt: IDirect3DDevice =
                CreateDirect3D11DeviceFromDXGIDevice(&device.cast::<IDXGIDevice>()?)?.cast()?;
            let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
            let item: GraphicsCaptureItem = if monitor.is_window() {
                interop
                    .CreateForWindow(HWND(monitor.id as _))
                    .map_err(|_| "sources.unsupported")?
            } else {
                interop.CreateForMonitor(HMONITOR(monitor.id as _))?
            };
            // WGC omits some non-client pixels. Report the size of the
            // actual selected window surface to the board finder and picker.
            let size = item.Size()?;
            if size.Width <= 0
                || size.Height <= 0
                || i64::from(size.Width) * i64::from(size.Height) > 64 * 1024 * 1024
            {
                return Err("sources.size".into());
            }
            if monitor.is_window() {
                monitor.bounds.right = monitor.bounds.left.saturating_add(size.Width);
                monitor.bounds.bottom = monitor.bounds.top.saturating_add(size.Height);
            } else if (size.Width as usize, size.Height as usize)
                != (monitor.width(), monitor.height())
            {
                return Err("sources.display_changed".into());
            }
            monitor.validate()?;
            let closed = Arc::new(AtomicBool::new(false));
            let signal = closed.clone();
            let token = item.Closed(&TypedEventHandler::new(move |_, _| {
                signal.store(true, Ordering::Release);
                Ok(())
            }))?;
            let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
                &winrt,
                DirectXPixelFormat::B8G8R8A8UIntNormalized,
                2,
                size,
            )?;
            let session = pool.CreateCaptureSession(&item)?;
            let _ = session.SetIsCursorCaptureEnabled(false);
            session.StartCapture()?;
            Ok(Self {
                session,
                pool,
                device,
                context,
                staging: None,
                monitor,
                item,
                closed,
                token,
                _apartment: apartment,
            })
        }
    }
    pub fn monitor(&self) -> Monitor {
        self.monitor
    }

    pub fn covered(&self, area: Region) -> bool {
        // A removed display must reach next() and terminate the stream, even
        // when the widget still overlaps its old coordinates.
        self.monitor.covered(area.x, area.y, area.side)
            && !self.closed.load(Ordering::Acquire)
            && self.monitor.validate().is_ok()
    }

    pub fn next(&mut self, area: Option<Region>) -> Result<Option<Vec<u8>>> {
        if self.closed.load(Ordering::Acquire) {
            return Err(changed(self.monitor).into());
        }
        self.monitor.validate()?;
        let (w, h) = (self.monitor.width(), self.monitor.height());
        let (x, y, width, height) = crop(w, h, area).ok_or("sources.bounds")?;
        let frame = match self.pool.TryGetNextFrame() {
            Ok(frame) => frame,
            // A null WinRT object with S_OK just means the pool is empty.
            Err(err) if err.code().is_ok() => return Ok(None),
            Err(err) => return Err(err.into()),
        };
        let size = frame.ContentSize()?;
        if size.Width as usize != w || size.Height as usize != h {
            let _ = frame.Close();
            return Err(changed(self.monitor).into());
        }
        let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
        unsafe {
            let source: ID3D11Texture2D = access.GetInterface()?;
            if !matches!(&self.staging,Some((a,b,_)) if (*a,*b)==(width,height)) {
                let desc = D3D11_TEXTURE2D_DESC {
                    Width: width as _,
                    Height: height as _,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Usage: D3D11_USAGE_STAGING,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as _,
                    ..Default::default()
                };
                let mut texture = None;
                self.device
                    .CreateTexture2D(&desc, None, Some(&mut texture))?;
                self.staging = Some((width, height, texture.ok_or(Error::from(E_FAIL))?));
            }
            let texture = &self.staging.as_ref().unwrap().2;
            let rect = D3D11_BOX {
                left: x as _,
                top: y as _,
                front: 0,
                right: (x + width) as _,
                bottom: (y + height) as _,
                back: 1,
            };
            self.context
                .CopySubresourceRegion(texture, 0, 0, 0, 0, &source, 0, Some(&rect));
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.context
                .Map(texture, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            // Only read the active pixels, never the trailing padding in RowPitch.
            let mut rgba = Vec::with_capacity(width * height * 4);
            for row in 0..height {
                let ptr = mapped
                    .pData
                    .cast::<u8>()
                    .add(row * mapped.RowPitch as usize);
                rgba.extend_from_slice(std::slice::from_raw_parts(ptr, width * 4));
            }
            self.context.Unmap(texture, 0);
            frame.Close()?;
            for px in rgba.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
                px[3] = 255;
            }
            Ok(Some(rgba))
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        let _ = self.item.RemoveClosed(self.token);
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

fn changed(monitor: Monitor) -> &'static str {
    if monitor.is_window() {
        "sources.window_changed"
    } else {
        "sources.display_changed"
    }
}

fn crop(w: usize, h: usize, area: Option<Region>) -> Option<(usize, usize, usize, usize)> {
    let (x, y, width, height) = area.map_or((0, 0, w, h), |r| (r.x, r.y, r.side, r.side));
    (width > 0 && height > 0 && x.checked_add(width)? <= w && y.checked_add(height)? <= h)
        .then_some((x, y, width, height))
}

/// One explicit preview request on a background worker. Drop WGC as soon as
/// one frame is available, even if the caller keeps the returned pixels.
pub fn preview(monitor: Monitor) -> std::result::Result<(Monitor, Vec<u8>), String> {
    let mut stream = Stream::start(monitor).map_err(|e| e.to_string())?;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if let Some(mut pixels) = stream.next(None).map_err(|e| e.to_string())? {
            let source = stream.monitor();
            source.mask_widget(&mut pixels);
            return Ok((source, pixels));
        }
        std::thread::sleep(Duration::from_millis(12));
    }
    Err("sources.timeout".into())
}

#[cfg(test)]
mod tests {
    use super::{Region, crop};
    #[test]
    fn invalid_or_outdated_crop_never_expands_to_display() {
        assert_eq!(crop(800, 600, None), Some((0, 0, 800, 600)));
        let r = Region {
            x: 200,
            y: 0,
            side: 600,
        };
        assert_eq!(crop(800, 600, Some(r)), Some((200, 0, 600, 600)));
        for bad in [
            Region { x: 201, ..r },
            Region { y: usize::MAX, ..r },
            Region { side: 0, ..r },
        ] {
            assert!(crop(800, 600, Some(bad)).is_none());
        }
    }
}
