//! Direct3D objects stay on the worker thread and are released through their COM wrappers.
use super::*;
use std::time::{Duration, Instant};
use windows::{
    Win32::{
        Foundation::HMODULE,
        Graphics::{
            Direct3D::{Fxc::D3DCompile, *},
            Direct3D11::*,
            Dxgi::{Common::DXGI_FORMAT_R32_UINT, *},
        },
    },
    core::{Interface, PCSTR, s},
};
type ResultOf<T> = Result<T, String>;
fn detail(error: windows::core::Error) -> String {
    format!("Direct3D 11 · {error}. Проверьте драйвер и поддержку уровня 11.0.")
}
fn required<T>(value: Option<T>) -> ResultOf<T> {
    value.ok_or_else(|| "Direct3D не вернул созданный ресурс.".to_owned())
}
fn adapters() -> ResultOf<Vec<(String, IDXGIAdapter)>> {
    // SAFETY: all DXGI interfaces are obtained from the factory and retained while queried.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().map_err(detail)?;
        let mut cards = Vec::new();
        for i in 0..64 {
            let item = match factory.EnumAdapters1(i) {
                Ok(item) => item,
                Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                Err(e) => return Err(detail(e)),
            };
            let desc = item.GetDesc1().map_err(detail)?;
            if desc.Flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 | DXGI_ADAPTER_FLAG_REMOTE.0) as u32 != 0
            {
                continue;
            }
            let end = desc
                .Description
                .iter()
                .position(|v| *v == 0)
                .unwrap_or(desc.Description.len());
            let name = String::from_utf16_lossy(&desc.Description[..end]);
            cards.push((
                format!(
                    "{name} · выделено {} МиБ · общая память {} МиБ",
                    desc.DedicatedVideoMemory >> 20,
                    desc.SharedSystemMemory >> 20
                ),
                item.cast().map_err(detail)?,
            ));
        }
        Ok(cards)
    }
}
struct Session {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    output: ID3D11Buffer,
    readback: ID3D11Buffer,
    view: ID3D11UnorderedAccessView,
    expected: Vec<u32>,
}
impl Session {
    fn new(adapter: Option<&IDXGIAdapter>) -> ResultOf<Self> {
        let lanes = if adapter.is_some() { 131072u32 } else { 1024 };
        let driver = if adapter.is_some() {
            D3D_DRIVER_TYPE_UNKNOWN
        } else {
            D3D_DRIVER_TYPE_WARP
        };
        // SAFETY: all out-pointers live for the duration of their calls. Shader source is an
        // embedded literal and the code blob stays alive until CreateComputeShader returns.
        unsafe {
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(
                adapter,
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_FLAG(0),
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .map_err(detail)?;
            let device = required(device)?;
            let context = required(context)?;
            let source = include_bytes!("check.hlsl");
            let mut blob = None;
            D3DCompile(
                source.as_ptr().cast(),
                source.len(),
                PCSTR::null(),
                None,
                None,
                s!("main"),
                s!("cs_5_0"),
                0,
                0,
                &mut blob,
                None,
            )
            .map_err(detail)?;
            let blob = required(blob)?;
            let code = std::slice::from_raw_parts(
                blob.GetBufferPointer().cast::<u8>(),
                blob.GetBufferSize(),
            );
            let mut shader = None;
            device
                .CreateComputeShader(code, None, Some(&mut shader))
                .map_err(detail)?;
            let shader = required(shader)?;
            let mut output = None;
            let mut readback = None;
            let bytes = lanes * 4;
            device
                .CreateBuffer(
                    &D3D11_BUFFER_DESC {
                        ByteWidth: bytes,
                        Usage: D3D11_USAGE_DEFAULT,
                        BindFlags: D3D11_BIND_UNORDERED_ACCESS.0 as u32,
                        ..Default::default()
                    },
                    None,
                    Some(&mut output),
                )
                .map_err(detail)?;
            let output = required(output)?;
            device
                .CreateBuffer(
                    &D3D11_BUFFER_DESC {
                        ByteWidth: bytes,
                        Usage: D3D11_USAGE_STAGING,
                        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                        ..Default::default()
                    },
                    None,
                    Some(&mut readback),
                )
                .map_err(detail)?;
            let readback = required(readback)?;
            let desc = D3D11_UNORDERED_ACCESS_VIEW_DESC {
                Format: DXGI_FORMAT_R32_UINT,
                ViewDimension: D3D11_UAV_DIMENSION_BUFFER,
                Anonymous: D3D11_UNORDERED_ACCESS_VIEW_DESC_0 {
                    Buffer: D3D11_BUFFER_UAV {
                        FirstElement: 0,
                        NumElements: lanes,
                        Flags: 0,
                    },
                },
            };
            let mut view = None;
            device
                .CreateUnorderedAccessView(&output, Some(&desc), Some(&mut view))
                .map_err(detail)?;
            let view = required(view)?;
            context.CSSetShader(&shader, None);
            context.CSSetUnorderedAccessViews(0, 1, Some(&Some(view.clone())), None);
            Ok(Self {
                device,
                context,
                output,
                readback,
                view,
                expected: (0..lanes).map(reference).collect(),
            })
        }
    }
    fn pass(&self, ctx: &Context) -> ResultOf<()> {
        if ctx.cancelled() {
            return Err("Отменено".into());
        }
        // SAFETY: dispatch writes exactly ByteWidth / 4 values. Mapping is read-only,
        // consumes a complete copy of the same size, and never outlives Unmap.
        unsafe {
            self.context
                .ClearUnorderedAccessViewUint(&self.view, &[0; 4]);
            self.context.Dispatch(self.expected.len() as u32 / 64, 1, 1);
            self.context.CopyResource(&self.readback, &self.output);
            self.context.Flush();
            let start = Instant::now();
            let mut data = D3D11_MAPPED_SUBRESOURCE::default();
            loop {
                if ctx.cancelled() {
                    return Err("Отменено".into());
                }
                if start.elapsed() > Duration::from_secs(4) {
                    return Err("GPU не ответил за 4 секунды. Проверка остановлена.".into());
                }
                match self.context.Map(
                    &self.readback,
                    0,
                    D3D11_MAP_READ,
                    D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32,
                    Some(&mut data),
                ) {
                    Ok(()) => break,
                    Err(e) if e.code() == DXGI_ERROR_WAS_STILL_DRAWING => {
                        std::thread::sleep(Duration::from_millis(1))
                    }
                    Err(e) => return Err(detail(e)),
                }
            }
            let result = if data.pData.is_null() {
                Err("Пустой ответ Direct3D.".into())
            } else {
                compare(
                    &self.expected,
                    std::slice::from_raw_parts(data.pData.cast::<u32>(), self.expected.len()),
                )
            };
            self.context.Unmap(&self.readback, 0);
            self.device.GetDeviceRemovedReason().map_err(detail)?;
            result
        }
    }
}

pub(super) fn run(action: &str, input: &str, ctx: &Context) -> Report {
    let cards = adapters()?;
    if cards.is_empty() {
        return Err(
            "Нет доступного аппаратного адаптера Direct3D. Программный рендерер исключён.".into(),
        );
    }
    if action == "adapters" {
        return Ok(cards
            .iter()
            .enumerate()
            .map(|(i, (name, _))| format!("{} · {name}", i + 1))
            .collect::<Vec<_>>()
            .join("\n"));
    }
    let (index, seconds) = options(input)?;
    let (name, adapter) = cards
        .get(index)
        .ok_or("Адаптер не найден. Обновите список.")?;
    let session = Session::new(Some(adapter))?;
    let start = Instant::now();
    let mut passes = 0u64;
    while start.elapsed() < Duration::from_secs(seconds) {
        session.pass(ctx)?;
        passes += 1;
    }
    Ok(format!(
        "{name}\nDirectCompute · {:.2} с · {passes} проходов\nСверено {} значений. Расхождений нет.\nПроверены целочисленные вычисления и возврат буфера. Тест не проверяет всю видеопамять, температуру или стабильность в играх.",
        start.elapsed().as_secs_f64(),
        passes * session.expected.len() as u64
    ))
}
pub(super) fn smoke(ctx: &Context) -> Report {
    let session = Session::new(None)?;
    for _ in 0..2 {
        session.pass(ctx)?;
    }
    Ok("Direct3D 11 WARP · 2 × 1024 значения сверены с CPU. Физическая видеокарта не задействована.".into())
}
