//! The render target, swap chain and all D3D resources belong to one visible window.
use directx::Win32::Foundation::{HMODULE, HWND};
use directx::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0,
};
use directx::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_FLAG, D3D11_SDK_VERSION, D3D11CreateDeviceAndSwapChain, ID3D11Device,
    ID3D11DeviceContext, ID3D11RenderTargetView, ID3D11Texture2D,
};
use directx::Win32::Graphics::Dxgi::{
    Common::{DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, DXGI_MODE_DESC, DXGI_SAMPLE_DESC},
    DXGI_MWA_NO_ALT_ENTER, DXGI_PRESENT, DXGI_SWAP_CHAIN_DESC, DXGI_SWAP_CHAIN_FLAG,
    DXGI_SWAP_EFFECT_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIFactory, IDXGISwapChain,
};
use directx::core::BOOL;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

pub struct Painter {
    renderer: egui_directx11::Renderer,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    swap: IDXGISwapChain,
    target: Option<ID3D11RenderTargetView>,
    size: (u32, u32),
    #[cfg(feature = "simulation-only")]
    pub capture: bool,
}

impl Painter {
    #[cfg(feature = "simulation-only")]
    fn snapshot(&self) -> Result<(), Box<dyn std::error::Error>> {
        use directx::Win32::Graphics::Direct3D11::{
            D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_TEXTURE2D_DESC,
            D3D11_USAGE_STAGING,
        };
        // Read this program's rendered back buffer before Present, excluding overlapping
        // applications, the desktop and other monitors. Respect the device's row stride.
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        let mut copy = None;
        let mut map = D3D11_MAPPED_SUBRESOURCE::default();
        let mut pixels = Vec::new();
        unsafe {
            let buffer: ID3D11Texture2D = self.swap.GetBuffer(0)?;
            buffer.GetDesc(&mut desc);
            desc.BindFlags = 0;
            desc.MiscFlags = 0;
            desc.Usage = D3D11_USAGE_STAGING;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            self.device.CreateTexture2D(&desc, None, Some(&mut copy))?;
            let copy = copy.ok_or("missing staging buffer")?;
            self.context.CopyResource(&copy, &buffer);
            self.context
                .Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            for i in 0..desc.Height as usize {
                let row = map.pData.cast::<u8>().add(i * map.RowPitch as usize);
                pixels.extend_from_slice(std::slice::from_raw_parts(row, desc.Width as usize * 4));
            }
            self.context.Unmap(&copy, 0);
        }
        let path = std::path::PathBuf::from(
            std::env::var_os("BIOSTAR_LED_PROTOTYPE_CONFIG").ok_or("profile")?,
        )
        .with_file_name("frame.png");
        image::save_buffer(
            path,
            &pixels,
            desc.Width,
            desc.Height,
            image::ColorType::Rgba8,
        )?;
        Ok(())
    }

    pub fn new(window: &Window) -> Result<Self, String> {
        let RawWindowHandle::Win32(handle) =
            window.window_handle().map_err(|e| e.to_string())?.as_raw()
        else {
            return Err("无法获取 Windows 窗口句柄。".into());
        };
        let size = window.inner_size();
        let desc = DXGI_SWAP_CHAIN_DESC {
            OutputWindow: HWND(handle.hwnd.get() as _),
            Windowed: BOOL(1),
            BufferDesc: DXGI_MODE_DESC {
                Width: size.width,
                Height: size.height,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
                ..Default::default()
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            SwapEffect: DXGI_SWAP_EFFECT_DISCARD,
            Flags: 0,
        };
        // WARP also works in remote sessions and on systems without a supported GPU.
        Self::create(&desc, D3D_DRIVER_TYPE_HARDWARE).or_else(|first| {
            Self::create(&desc, D3D_DRIVER_TYPE_WARP).map_err(|fallback| {
                format!("Direct3D 11 初始化失败（{first}，软件绘制 {fallback}）。")
            })
        })
    }

    fn create(desc: &DXGI_SWAP_CHAIN_DESC, driver: D3D_DRIVER_TYPE) -> Result<Self, String> {
        let mut device = None;
        let mut context = None;
        let mut swap = None;
        // The descriptor borrows the owning Window's live HWND. COM outputs are owned by
        // this thread and dropped before the owning Window. No raw buffers outlive a call.
        unsafe {
            D3D11CreateDeviceAndSwapChain(
                None,
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_FLAG(0),
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(desc),
                Some(&mut swap),
                Some(&mut device),
                None,
                Some(&mut context),
            )
        }
        .map_err(|e| e.to_string())?;
        let device = device.ok_or("缺少 D3D 设备。")?;
        let swap = swap.ok_or("缺少 DXGI 交换链。")?;
        let context = context.ok_or("缺少设备上下文。")?;
        let factory: IDXGIFactory = unsafe { swap.GetParent() }.map_err(|e| e.to_string())?;
        unsafe { factory.MakeWindowAssociation(desc.OutputWindow, DXGI_MWA_NO_ALT_ENTER) }
            .map_err(|e| e.to_string())?;
        let renderer = egui_directx11::Renderer::new(&device).map_err(|e| e.to_string())?;
        Ok(Self {
            renderer,
            device,
            context,
            swap,
            target: None,
            size: (desc.BufferDesc.Width, desc.BufferDesc.Height),
            #[cfg(feature = "simulation-only")]
            capture: false,
        })
    }

    pub fn paint(
        &mut self,
        window: &Window,
        egui: &egui::Context,
        frame: egui_directx11::RendererOutput,
    ) -> Result<(), String> {
        let size = window.inner_size();
        if size.width == 0 || size.height == 0 {
            return Ok(());
        }
        // Unbind and release all back-buffer references before resizing, including DPI changes.
        if self.size != (size.width, size.height) {
            self.target.take();
            unsafe {
                self.context.ClearState();
                self.swap.ResizeBuffers(
                    2,
                    size.width,
                    size.height,
                    DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
                    DXGI_SWAP_CHAIN_FLAG(0),
                )
            }
            .map_err(|e| e.to_string())?;
            self.size = (size.width, size.height);
        }
        if self.target.is_none() {
            let buffer: ID3D11Texture2D =
                unsafe { self.swap.GetBuffer(0) }.map_err(|e| e.to_string())?;
            unsafe {
                self.device
                    .CreateRenderTargetView(&buffer, None, Some(&mut self.target))
            }
            .map_err(|e| e.to_string())?;
        }
        let target = self.target.as_ref().ok_or("无法创建绘制目标。")?;
        unsafe {
            self.context
                .ClearRenderTargetView(target, &[0.006, 0.005, 0.01, 1.0]);
        }
        self.renderer
            .render(
                &self.context,
                target,
                egui,
                frame,
                window.scale_factor() as f32,
            )
            .map_err(|e| e.to_string())?;
        #[cfg(feature = "simulation-only")]
        if std::mem::take(&mut self.capture) {
            match self.snapshot() {
                Ok(()) => println!("captured"),
                Err(e) => println!("error {e}"),
            }
        }
        unsafe { self.swap.Present(1, DXGI_PRESENT(0)) }
            .ok()
            .map_err(|e| e.to_string())
    }
}

impl Drop for Painter {
    fn drop(&mut self) {
        unsafe {
            self.context.ClearState();
            self.context.Flush();
        }
    }
}
