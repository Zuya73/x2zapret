//! Direct3D objects stay on the worker thread and are released through their COM wrappers.
mod scene;
mod window;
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
// An indirect display can get a different DXGI LUID while using the same
// renderer. It must not add another required physical temperature sensor.
fn render_id(luid: windows::Win32::Foundation::LUID) -> Option<u128> {
    use windows::Wdk::Graphics::Direct3D::*;
    let mut open = D3DKMT_OPENADAPTERFROMLUID {
        AdapterLuid: luid,
        hAdapter: 0,
    };
    // SAFETY: all buffers live across the synchronous calls. Close the handle
    // on either query outcome. Older drivers may not expose a render GUID.
    unsafe {
        if D3DKMTOpenAdapterFromLuid(&mut open).is_err() {
            return None;
        }
        let mut guid = windows::core::GUID::zeroed();
        let mut query = D3DKMT_QUERYADAPTERINFO {
            hAdapter: open.hAdapter,
            Type: KMTQAITYPE_ADAPTERGUID_RENDER,
            pPrivateDriverData: std::ptr::from_mut(&mut guid).cast(),
            PrivateDriverDataSize: size_of_val(&guid) as u32,
        };
        let status = D3DKMTQueryAdapterInfo(&mut query);
        let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER {
            hAdapter: open.hAdapter,
        });
        (status.is_ok() && guid.to_u128() != 0).then_some(guid.to_u128())
    }
}

fn adapters() -> ResultOf<Vec<(String, IDXGIAdapter)>> {
    // SAFETY: all DXGI interfaces are obtained from the factory and retained while queried.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().map_err(detail)?;
        let mut cards = Vec::new();
        let mut renderers = std::collections::BTreeSet::new();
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
            // Never merge identical models by name, or assume two unknown
            // IDs are the same device if the query was unavailable.
            if let Some(id) = render_id(desc.AdapterLuid)
                && !renderers.insert(id)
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
const MIB: u32 = 1 << 20;
fn bytecode(source: &[u8], entry: PCSTR, profile: PCSTR) -> ResultOf<Vec<u8>> {
    // SAFETY: shader sources and entry points are embedded. Copy both bytecode
    // and diagnostics before their owning blobs go out of scope.
    unsafe {
        let (mut output, mut diagnostics) = (None, None);
        if let Err(e) = D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            PCSTR::null(),
            None,
            None,
            entry,
            profile,
            0,
            0,
            &mut output,
            Some(&mut diagnostics),
        ) {
            let message = diagnostics
                .map(|blob| {
                    let len = blob.GetBufferSize().min(1024);
                    String::from_utf8_lossy(std::slice::from_raw_parts(
                        blob.GetBufferPointer().cast::<u8>(),
                        len,
                    ))
                    .trim_end_matches('\0')
                    .to_owned()
                })
                .unwrap_or_else(|| detail(e));
            return Err(format!("Ошибка шейдера Direct3D · {message}"));
        }
        let blob = required(output)?;
        Ok(
            std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize())
                .to_vec(),
        )
    }
}
fn compile(device: &ID3D11Device, source: &[u8], entry: PCSTR) -> ResultOf<ID3D11ComputeShader> {
    let code = bytecode(source, entry, s!("cs_5_0"))?;
    let mut shader = None;
    unsafe {
        device
            .CreateComputeShader(&code, None, Some(&mut shader))
            .map_err(detail)?;
    }
    required(shader)
}
fn new_device(adapter: Option<&IDXGIAdapter>) -> ResultOf<(ID3D11Device, ID3D11DeviceContext)> {
    let driver = if adapter.is_some() {
        D3D_DRIVER_TYPE_UNKNOWN
    } else {
        D3D_DRIVER_TYPE_WARP
    };
    // SAFETY: the adapter and all out-pointers remain alive during device creation.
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
        Ok((required(device)?, required(context)?))
    }
}
struct Session {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    output: ID3D11Buffer,
    readback: ID3D11Buffer,
    view: ID3D11UnorderedAccessView,
    expected: Vec<u32>,
    shaders: Vec<ID3D11ComputeShader>,
    mib: u32,
}
impl Session {
    fn new(adapter: Option<&IDXGIAdapter>, mib: u32, ctx: &Context) -> ResultOf<Self> {
        if ctx.cancelled() {
            return Err("Отменено".into());
        }
        let lanes = if mib > 0 {
            mib * MIB / 4
        } else if adapter.is_some() {
            131072u32
        } else {
            1024
        };
        let (device, context) = new_device(adapter)?;
        // SAFETY: all interface out-pointers point to local Options.
        unsafe {
            let shaders = if mib == 0 {
                vec![compile(&device, include_bytes!("check.hlsl"), s!("main"))?]
            } else {
                let source = include_bytes!("memory.hlsl");
                vec![
                    compile(&device, source, s!("writeBase"))?,
                    compile(&device, source, s!("writeInverse"))?,
                ]
            };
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
                        ByteWidth: bytes.min(MIB),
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

            Ok(Self {
                device,
                context,
                output,
                readback,
                view,
                expected: if mib == 0 {
                    references(lanes, ctx)?
                } else {
                    Vec::new()
                },
                shaders,
                mib,
            })
        }
    }
    fn pass(&self, ctx: &Context, pass: u64, errors: &Errors) -> ResultOf<()> {
        if ctx.cancelled() {
            return Err("Отменено".into());
        }
        let inverse = self.mib > 0 && pass % 2 == 1;
        // SAFETY: Both kernels dispatch exactly ByteWidth / 4 threads. The memory
        // kernel uses 65536 words per row, and buffers are multiples of one MiB.
        unsafe {
            self.context
                .CSSetShader(&self.shaders[usize::from(inverse)], None);
            self.context
                .CSSetUnorderedAccessViews(0, 1, Some(&Some(self.view.clone())), None);
            if self.mib == 0 {
                self.context
                    .ClearUnorderedAccessViewUint(&self.view, &[0; 4]);
                self.context.Dispatch(self.expected.len() as u32 / 64, 1, 1);
            } else {
                self.context.Dispatch(1024, self.mib * 4, 1);
            }
            self.context
                .CSSetUnorderedAccessViews(0, 1, Some(&None), None);
        }
        for chunk in 0..self.mib.max(1) {
            if ctx.cancelled() {
                return Err("Отменено".into());
            }
            self.read_chunk(ctx, chunk, inverse, errors)?;
        }
        Ok(())
    }
    fn read_chunk(
        &self,
        ctx: &Context,
        chunk: u32,
        inverse: bool,
        errors: &Errors,
    ) -> ResultOf<()> {
        // SAFETY: readback holds one MiB or all compute results, whichever is
        // smaller. Unmap occurs before the next copy even on comparison failure.
        unsafe {
            if self.mib == 0 {
                self.context.CopyResource(&self.readback, &self.output);
            } else {
                let region = D3D11_BOX {
                    left: chunk * MIB,
                    top: 0,
                    front: 0,
                    right: (chunk + 1) * MIB,
                    bottom: 1,
                    back: 1,
                };
                self.context.CopySubresourceRegion(
                    &self.readback,
                    0,
                    0,
                    0,
                    0,
                    &self.output,
                    0,
                    Some(&region),
                );
            }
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
            } else if self.mib > 0 {
                check_memory(
                    chunk * MIB / 4,
                    inverse,
                    std::slice::from_raw_parts(data.pData.cast::<u32>(), (MIB / 4) as usize),
                    errors,
                )
            } else {
                compare(
                    &self.expected,
                    std::slice::from_raw_parts(data.pData.cast::<u32>(), self.expected.len()),
                    errors,
                )
            };
            self.context.Unmap(&self.readback, 0);
            self.device.GetDeviceRemovedReason().map_err(detail)?;
            result
        }
    }
}

pub(super) fn run(action: &str, input: &str, ctx: &Context, errors: &Errors) -> Report {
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
    let (index, seconds, amount) = config(action, input.split_once('@').map_or(input, |v| v.0))?;
    let (_, policy) = crate::loadtest::thermal::parameters(input, strict(action, seconds))?;
    let (name, adapter) = cards
        .get(index)
        .ok_or("Адаптер не найден. Обновите список.")?;
    let profile = name.split(" · ").next().unwrap_or(name);
    if action == "3d" {
        let mut frames = 0;
        let mut result = crate::loadtest::thermal::guarded(
            ctx,
            &["GPU"],
            cards.len(),
            policy,
            |local, _, temp| {
                let scene = scene::Scene::new(Some(adapter))?;
                crate::loadtest::graphics(local, action, seconds, temp, errors, |load| {
                    let (summary, count) = scene.play(adapter, load, seconds, amount)?;
                    frames = count;
                    Ok(format!("{name}\n{summary}"))
                })
            },
        )?;
        result.push_str(&crate::bench::record(
            ctx,
            "GPU",
            &format!("3D #{amount} · {profile}"),
            seconds,
            1,
            0,
            frames,
        ));
        return Ok(result);
    }
    let mib = amount;
    let groups: &[&str] = if action == "combined" {
        &["CPU", "GPU"]
    } else {
        &["GPU"]
    };
    let mut passes = 0;
    let mut result = crate::loadtest::thermal::guarded(
        ctx,
        groups,
        cards.len(),
        policy,
        |local, _, temp| {
            // Admit the workload before allocating its buffers or computing
            // the CPU reference. Keep setup outside the timed interval.
            if mib > 0 {
                check_budget(adapter, mib)?
            }
            let session = Session::new(Some(adapter), mib, local)?;
            crate::loadtest::graphics(local, action, seconds, temp, errors, |load| {
                let start = Instant::now();
                while start.elapsed() < Duration::from_secs(seconds) {
                    session.pass(load, passes, errors)?;
                    passes += 1;
                }
                let elapsed = start.elapsed().as_secs_f64();
                let verdict = if errors.count() == 0 {
                    "Расхождений нет."
                } else {
                    "Есть расхождения, проверьте журнал."
                };
                if mib > 0 {
                    let verified = passes * u64::from(mib);
                    let patterns = passes.min(2);
                    return Ok(format!(
                        "{name}\nVRAM · {elapsed:.2} с · {mib} МиБ · проходов {passes} · шаблонов {patterns} из 2. Сверено блоков по 1 МиБ · {verified}. {verdict}\nПроверен буфер Direct3D. Windows управляет его размещением. Тест не проверяет все физические ячейки."
                    ));
                }
                Ok(format!(
                    "{name}\nDirectCompute · {elapsed:.2} с · {passes} проходов\nСверено {} значений. {verdict}\nПроверены целочисленные вычисления и возврат буфера. Тест не проверяет всю видеопамять или стабильность в играх.",
                    passes * session.expected.len() as u64
                ))
            })
        },
    )?;
    if action != "combined" && errors.count() == 0 {
        let kind = if mib > 0 { "VRAM" } else { "GPU" };
        result.push_str(&crate::bench::record(
            ctx,
            kind,
            profile,
            seconds,
            1,
            mib.into(),
            passes,
        ));
    }
    Ok(result)
}
fn check_budget(adapter: &IDXGIAdapter, mib: u32) -> ResultOf<()> {
    let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
    let v3: IDXGIAdapter3 = adapter.cast().map_err(detail)?;
    // SAFETY: adapter remains alive and info is an initialized writable DXGI struct.
    let dedicated = unsafe {
        v3.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info)
            .map_err(detail)?;
        adapter.GetDesc().map_err(detail)?.DedicatedVideoMemory as u64
    };
    let bytes = u64::from(mib) * u64::from(MIB);
    if dedicated / 4 < bytes || info.Budget.saturating_sub(info.CurrentUsage) < bytes * 2 {
        return Err("Недостаточно выделенной видеопамяти или доступного бюджета DXGI. Уменьшите объём или закройте игры.".into());
    }
    Ok(())
}
pub(super) fn preview() -> ResultOf<Vec<u8>> {
    scene::preview()
}
pub(super) fn smoke(ctx: &Context) -> Report {
    let errors = Errors::new(true);
    let session = Session::new(None, 0, ctx)?;
    for pass in 0..2 {
        session.pass(ctx, pass, &errors)?
    }
    let memory = Session::new(None, 2, ctx)?;
    for pass in 0..2 {
        memory.pass(ctx, pass, &errors)?
    }
    scene::smoke()?;
    Ok("Direct3D 11 WARP · 2 × 1024 значения сверены с CPU. Буфер VRAM · два шаблона по 2 МиБ. 3D Flux · проверены два разных кадра WARP, Esc и закрытие скрытого окна. Физическая видеокарта не задействована.".into())
}
