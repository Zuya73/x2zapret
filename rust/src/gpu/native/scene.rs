//! D3D11 procedural 3D load. Live swap-chain and WARP previews use the same draw path.
use super::{window::Window, *};
use windows::Win32::{
    Foundation::{DXGI_STATUS_OCCLUDED, HWND},
    Graphics::Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC},
};

const SAMPLES: DXGI_SAMPLE_DESC = DXGI_SAMPLE_DESC {
    Count: 1,
    Quality: 0,
};
const SOURCE: &[u8] = include_bytes!("braid.hlsl");

pub(super) struct Scene {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    vertex: ID3D11VertexShader,
    pixel: ID3D11PixelShader,
    constants: ID3D11Buffer,
}
impl Scene {
    pub(super) fn new(adapter: Option<&IDXGIAdapter>) -> ResultOf<Self> {
        let (device, context) = new_device(adapter)?;
        let vs = bytecode(SOURCE, s!("vsMain"), s!("vs_5_0"))?;
        let ps = bytecode(SOURCE, s!("psMain"), s!("ps_5_0"))?;
        let (mut vertex, mut pixel, mut constants) = (None, None, None);
        // SAFETY: shader bytecode remains in scope and all out-pointers are local.
        unsafe {
            device
                .CreateVertexShader(&vs, None, Some(&mut vertex))
                .map_err(detail)?;
            device
                .CreatePixelShader(&ps, None, Some(&mut pixel))
                .map_err(detail)?;
            device
                .CreateBuffer(
                    &D3D11_BUFFER_DESC {
                        ByteWidth: 32,
                        Usage: D3D11_USAGE_DEFAULT,
                        BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                        ..Default::default()
                    },
                    None,
                    Some(&mut constants),
                )
                .map_err(detail)?;
        }
        Ok(Self {
            device,
            context,
            vertex: required(vertex)?,
            pixel: required(pixel)?,
            constants: required(constants)?,
        })
    }
    fn target(&self, texture: &ID3D11Texture2D) -> ResultOf<ID3D11RenderTargetView> {
        let mut view = None;
        unsafe {
            self.device
                .CreateRenderTargetView(texture, None, Some(&mut view))
                .map_err(detail)?;
        }
        required(view)
    }
    fn draw(
        &self,
        target: &ID3D11RenderTargetView,
        size: (u32, u32),
        time: f32,
        steps: f32,
        stats: [f32; 2],
    ) {
        let data = [
            size.0 as f32,
            size.1 as f32,
            time,
            steps,
            stats[0],
            stats[1],
            0.,
            0.,
        ];
        // SAFETY: the eight f32 words exactly fill cbuffer Frame. The vertex shader
        // generates the triangle from SV_VertexID and takes no vertex buffer.
        unsafe {
            let c = &self.context;
            c.UpdateSubresource(&self.constants, 0, None, data.as_ptr().cast(), 0, 0);
            c.OMSetRenderTargets(Some(&[Some(target.clone())]), None);
            c.RSSetViewports(Some(&[D3D11_VIEWPORT {
                Width: data[0],
                Height: data[1],
                MaxDepth: 1.,
                ..Default::default()
            }]));
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.VSSetShader(&self.vertex, None);
            c.PSSetShader(&self.pixel, None);
            c.PSSetConstantBuffers(0, Some(&[Some(self.constants.clone())]));
            c.Draw(3, 0);
        }
    }

    fn swap(
        &self,
        adapter: &IDXGIAdapter,
        window: &Window,
        size: (u32, u32),
    ) -> ResultOf<(IDXGISwapChain1, ID3D11RenderTargetView)> {
        // SAFETY: window is alive on this thread. Adapter and factory belong
        // to the same hardware D3D device. No fullscreen transitions allowed.
        unsafe {
            let hwnd = HWND(window.0);
            let factory: IDXGIFactory2 = adapter.GetParent().map_err(detail)?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: size.0,
                Height: size.1,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                SampleDesc: SAMPLES,
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                ..Default::default()
            };
            let chain = factory
                .CreateSwapChainForHwnd(&self.device, hwnd, &desc, None, None)
                .map_err(detail)?;
            factory
                .MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER)
                .map_err(detail)?;
            let buffer: ID3D11Texture2D = chain.GetBuffer(0).map_err(detail)?;
            Ok((chain, self.target(&buffer)?))
        }
    }

    pub(super) fn play(
        &self,
        adapter: &IDXGIAdapter,
        ctx: &Context,
        seconds: u64,
        quality: u32,
    ) -> ResultOf<(String, u64)> {
        let (width, height, budget) = preset(quality)?;
        if ctx.cancelled() {
            return Err("Проверка 3D отменена.".into());
        }
        let window = Window::open()?;
        let (chain, target) = self.swap(adapter, &window, (width, height))?;
        window.show();
        let start = Instant::now();
        let limit = Duration::from_secs(seconds);
        let mut tick = start;
        let mut count = 0u64;
        let mut previous = 0;
        let mut fps = 0.;
        let mut longest = Duration::ZERO;
        // A nonblocking Present keeps ESC and the thermal watchdog responsive
        // even while the GPU queue is full. Never enqueue another frame on a retry.
        while start.elapsed() < limit {
            if ctx.cancelled() || window.closed() {
                return Err("Проверка 3D остановлена.".into());
            }
            let frame = Instant::now();
            self.draw(
                &target,
                (width, height),
                start.elapsed().as_secs_f32(),
                budget,
                [fps as f32, start.elapsed().as_secs_f32() / seconds as f32],
            );
            loop {
                let status = unsafe { chain.Present(0, DXGI_PRESENT_DO_NOT_WAIT) };
                if status == DXGI_STATUS_OCCLUDED {
                    return Err("Окно 3D скрыто. Тест остановлен.".into());
                }
                if status != DXGI_ERROR_WAS_STILL_DRAWING {
                    status.ok().map_err(detail)?;
                    break;
                }
                if ctx.cancelled() || window.closed() {
                    return Err("Проверка 3D остановлена.".into());
                }
                if frame.elapsed() > Duration::from_secs(3) {
                    return Err("GPU не принял кадр за 3 секунды. Проверка 3D остановлена.".into());
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            count += 1;
            longest = longest.max(frame.elapsed());
            if tick.elapsed() >= Duration::from_millis(400) {
                fps = (count - previous) as f64 / tick.elapsed().as_secs_f64();
                window.caption(fps, width, height);
                tick = Instant::now();
                previous = count;
            }
        }
        unsafe {
            self.device.GetDeviceRemovedReason().map_err(detail)?;
        }
        let elapsed = start.elapsed().as_secs_f64();
        let fps = count as f64 / elapsed;
        let ms = longest.as_secs_f64() * 1000.;
        Ok((
            format!(
                "Flux · 3D · {width}×{height} · уровень {quality}/3 · {elapsed:.2} с\nОтправлено кадров · {count} · в среднем {fps:.1} FPS. Максимальное время отправки кадра {ms:.2} мс.\nНагрузка Direct3D 11. Артефакты оцениваются визуально. FPS учитывает работу драйвера и очереди вывода."
            ),
            count,
        ))
    }

    fn render(&self, w: u32, h: u32, seconds: f32) -> ResultOf<Vec<u8>> {
        let mut desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: SAMPLES,
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..Default::default()
        };
        // SAFETY: only small, constant preview dimensions are used. Copy row by
        // row to skip driver padding. Unmap before returning the owned pixels.
        unsafe {
            let (mut texture, mut staging) = (None, None);
            self.device
                .CreateTexture2D(&desc, None, Some(&mut texture))
                .map_err(detail)?;
            desc.Usage = D3D11_USAGE_STAGING;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            desc.BindFlags = 0;
            self.device
                .CreateTexture2D(&desc, None, Some(&mut staging))
                .map_err(detail)?;
            let texture = required(texture)?;
            let staging = required(staging)?;
            self.draw(&self.target(&texture)?, (w, h), seconds, 72., [0., -1.]);
            self.context.OMSetRenderTargets(None, None);
            self.context.CopyResource(&staging, &texture);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .map_err(detail)?;
            let mut output = Vec::with_capacity((w * h * 4) as usize);
            if !mapped.pData.is_null() && mapped.RowPitch >= w * 4 {
                for y in 0..h as usize {
                    let row = mapped.pData.cast::<u8>().add(y * mapped.RowPitch as usize);
                    output.extend_from_slice(std::slice::from_raw_parts(row, (w * 4) as usize));
                }
            }
            self.context.Unmap(&staging, 0);
            let (pixels, tail) = output.as_chunks::<4>();
            let valid = tail.is_empty() && pixels.iter().all(|p| p[3] == 255);
            if !valid || !pixels.iter().any(|p| p[0] > 120 || p[2] > 120) {
                return Err("Не удалось отрисовать контрольный кадр Flux.".into());
            }
            Ok(output)
        }
    }
}

pub(super) fn smoke() -> ResultOf<()> {
    std::thread::Builder::new()
        .name("x2-3d-window-check".into())
        .spawn(window::smoke)
        .map_err(|_| "Не удалось запустить проверку окна 3D.")?
        .join()
        .map_err(|_| "Поток окна 3D остановлен.")??;
    let scene = Scene::new(None)?;
    let first = scene.render(160, 90, 0.)?;
    let second = scene.render(160, 90, 1.3)?;
    let changed = first
        .iter()
        .zip(second)
        .filter(|(a, b)| a.abs_diff(*b) > 10)
        .count();
    if changed < first.len() / 20 {
        return Err("Сцена 3D не движется.".into());
    }
    Ok(())
}
pub(super) fn preview() -> ResultOf<Vec<u8>> {
    let (width, height) = (960u32, 540u32);
    let pixels = Scene::new(None)?.render(width, height, 0.28)?;
    let mut bmp = Vec::with_capacity(pixels.len() + 54);
    bmp.extend_from_slice(b"BM");
    for n in [
        54 + width * height * 4,
        0,
        54,
        40,
        width,
        height,
        1 | (32 << 16),
        0,
        width * height * 4,
        0,
        0,
        0,
        0,
    ] {
        bmp.extend_from_slice(&n.to_le_bytes());
    }
    for row in pixels.chunks_exact((width * 4) as usize).rev() {
        for p in row.as_chunks::<4>().0 {
            bmp.extend_from_slice(&[p[2], p[1], p[0], p[3]])
        }
    }
    Ok(bmp)
}
