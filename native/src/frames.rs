//! One D3D11 device and staging texture per capture worker. No audio or disk recording.
use crate::platform::Monitor;
use windows::{
    Graphics::{
        Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession},
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
    },
    Win32::{
        Foundation::{E_FAIL, HMODULE},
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
    core::{Error, Interface, Result, factory},
};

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
    _apartment: Apartment,
}

impl Stream {
    // Must be created and dropped on the same worker thread.
    pub fn start(monitor: Monitor) -> Result<Self> {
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
            let item: GraphicsCaptureItem = interop.CreateForMonitor(HMONITOR(monitor.id as _))?;
            let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
                &winrt,
                DirectXPixelFormat::B8G8R8A8UIntNormalized,
                2,
                item.Size()?,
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
                _apartment: apartment,
            })
        }
    }
    pub fn next(&mut self, area: Option<Region>) -> Result<Option<Vec<u8>>> {
        let frame = match self.pool.TryGetNextFrame() {
            Ok(frame) => frame,
            // A null WinRT object with S_OK just means the pool is empty.
            Err(err) if err.code().is_ok() => return Ok(None),
            Err(err) => return Err(err),
        };
        let size = frame.ContentSize()?;
        let (w, h) = (self.monitor.width(), self.monitor.height());
        let (x, y, width, height) = area.map_or((0, 0, w, h), |r| (r.x, r.y, r.side, r.side));
        if size.Width as usize != w
            || size.Height as usize != h
            || x + width > w
            || y + height > h
            || width == 0
            || height == 0
        {
            return Err(Error::new(E_FAIL, "Изменилось разрешение монитора"));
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
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}
