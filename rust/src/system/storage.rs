use super::{Context, Report, check, command, files, io, stamp};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(any(windows, test))]
fn nvme_report(page: &[u8]) -> Option<String> {
    let p = page.get(..512)?;
    if p.iter().all(|&b| b == 0) || p.iter().all(|&b| b == 255) {
        return None;
    }
    let count = |offset: usize| {
        let mut b = [0; 16];
        b.copy_from_slice(&p[offset..offset + 16]);
        u128::from_le_bytes(b)
    };
    let temperature = u16::from_le_bytes([p[1], p[2]]);
    let temp = match temperature {
        0 | 65535 => "нет данных".to_string(),
        n => format!("{} °C", n as i32 - 273),
    };
    let warning = if p[0] == 0 {
        "нет".into()
    } else {
        format!("0x{:02X} · проверьте резервные копии", p[0])
    };
    Some(format!(
        "NVMe SMART · температура {temp} · износ {} % · прочитано {:.3} ТБ · записано {:.3} ТБ · включений {} · часов {} · аварийных отключений {} · ошибок носителя {} · критические флаги: {warning}",
        p[5],
        count(32) as f64 * 512000.0 / 1e12,
        count(48) as f64 * 512000.0 / 1e12,
        count(112),
        count(128),
        count(144),
        count(160)
    ))
}
#[cfg(not(windows))]
pub(super) fn nvme(_: u32) -> Option<String> {
    None
}

#[cfg(windows)]
pub(super) fn nvme(device: u32) -> Option<String> {
    use std::ffi::c_void;
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn DeviceIoControl(
            handle: *mut c_void,
            code: u32,
            input: *mut u8,
            input_len: u32,
            output: *mut u8,
            output_len: u32,
            returned: *mut u32,
            overlapped: *mut c_void,
        ) -> i32;
    }
    let disk = OpenOptions::new()
        .access_mode(0)
        .share_mode(3)
        .open(format!(r"\\.\PhysicalDrive{device}"))
        .ok()?;
    // IOCTL_STORAGE_QUERY_PROPERTY, NVMe SMART / Health log page 02h. No device write access.
    let mut buffer = [0u8; 560];
    for (offset, n) in [(0, 50u32), (8, 3), (12, 2), (16, 2), (24, 40), (28, 512)] {
        buffer[offset..offset + 4].copy_from_slice(&n.to_le_bytes());
    }
    let mut size = 0;
    let ptr = buffer.as_mut_ptr();
    // SAFETY: the handle stays open and the same 560-byte buffer is used for this synchronous buffered query.
    if unsafe {
        DeviceIoControl(
            disk.as_raw_handle(),
            0x002D1400,
            ptr,
            560,
            ptr,
            560,
            &mut size,
            std::ptr::null_mut(),
        )
    } == 0
        || size != 560
    {
        return None;
    }
    let read = |offset: usize| {
        let mut bytes = [0; 4];
        bytes.copy_from_slice(&buffer[offset..offset + 4]);
        u32::from_le_bytes(bytes)
    };
    if read(0) != 48 || read(4) != 48 || read(24) != 40 || read(28) != 512 {
        return None;
    }
    nvme_report(&buffer[48..])
}

fn verified_binary(ctx: &Context) -> Result<(File, PathBuf), String> {
    let path = ctx
        .bundle
        .join("vendor")
        .join("diskspd")
        .join("bin")
        .join("diskspd.exe");
    files::verified_path(&path)?;
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.share_mode(1);
    }
    let mut binary = opts.open(&path).map_err(io)?;
    let mut data = Vec::new();
    (&mut binary)
        .take(525705)
        .read_to_end(&mut data)
        .map_err(io)?;
    if data.len() != 525704
        || format!("{:x}", Sha256::digest(&data))
            != "dd4e57e1e8ccaf5d6437938f8aab7f17e9a1e6d8fba8a093006b7cadf16faea2"
    {
        return Err("Не совпадает контрольная сумма DiskSpd 2.3. Тест остановлен.".into());
    }
    Ok((binary, path))
}
#[cfg(windows)]
pub(super) fn free_space(path: &Path) -> Result<u64, String> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            path: *const u16,
            free: *mut u64,
            total: *mut u64,
            all_free: *mut u64,
        ) -> i32;
    }
    let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut available = 0;
    // SAFETY: wide is NUL terminated; the last two result pointers are optional.
    if unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err(io(std::io::Error::last_os_error()));
    }
    Ok(available)
}
#[cfg(not(windows))]
pub(super) fn free_space(_: &Path) -> Result<u64, String> {
    Err("DiskSpd поддерживается только в Windows.".into())
}

struct TestFile(PathBuf);
impl Drop for TestFile {
    fn drop(&mut self) {
        if files::verified_path(&self.0).is_ok() {
            let _ = fs::remove_file(&self.0);
        }
    }
}
fn child<'a, 'input>(
    node: roxmltree::Node<'a, 'input>,
    tag: &str,
) -> Result<roxmltree::Node<'a, 'input>, String> {
    let mut found = node.children().filter(|n| n.has_tag_name(tag));
    let first = found
        .next()
        .ok_or_else(|| format!("В отчёте DiskSpd нет поля {tag}."))?;
    if found.next().is_some() {
        return Err(format!("Повтор поля {tag} в отчёте DiskSpd."));
    }
    Ok(first)
}
fn value<'a>(node: roxmltree::Node<'a, '_>, tag: &str) -> Result<&'a str, String> {
    let item = child(node, tag)?;
    if item.children().count() != 1 {
        return Err(format!("Неоднозначное поле {tag}."));
    }
    item.text()
        .map(str::trim)
        .ok_or_else(|| format!("Нет значения {tag}."))
}
fn measurement(xml: &str, expected: &str, block: u64, write: bool) -> Report {
    // DiskSpd 2.3 adds histogram counts to the opening Latency element. Read
    // measurements only from the result span, never the nested profile template.
    if xml.len() > 4 * 1024 * 1024 {
        return Err("Слишком большой отчёт DiskSpd.".into());
    }
    let doc = roxmltree::Document::parse_with_options(
        xml,
        roxmltree::ParsingOptions {
            allow_dtd: false,
            nodes_limit: 200_000,
            ..Default::default()
        },
    )
    .map_err(|_| "Некорректный XML DiskSpd.")?;
    let root = doc.root_element();
    let span = if root.has_tag_name("TimeSpan") {
        root
    } else {
        child(root, "TimeSpan")?
    };
    let duration = value(span, "TestTimeSeconds")?
        .parse::<f64>()
        .map_err(|_| "Некорректное время.")?;
    if !(0.1..=60.0).contains(&duration) {
        return Err("Недостоверная длительность теста.".into());
    }
    let target = child(child(span, "Thread")?, "Target")?;
    let path = value(target, "Path")?;
    if !path.eq_ignore_ascii_case(expected) {
        return Err("Отчёт получен для другого файла.".into());
    }
    let num = |key: &str| -> Result<u64, String> {
        value(target, key)?
            .parse()
            .map_err(|_| "Некорректный счётчик DiskSpd.".into())
    };
    let (mode, other, label) = if write {
        ("Write", "Read", "Запись")
    } else {
        ("Read", "Write", "Чтение")
    };
    let bytes = num(&format!("{mode}Bytes"))?;
    let ops = num(&format!("{mode}Count"))?;
    let other_bytes = format!("{other}Bytes");
    if ops == 0
        || ops.checked_mul(block) != Some(bytes)
        || num(&format!("{other}Count"))? != 0
        || (target
            .children()
            .any(|item| item.has_tag_name(other_bytes.as_str()))
            && num(&other_bytes)? != 0)
    {
        return Err("Неожиданные счётчики DiskSpd.".into());
    }
    let hist = child(span, "Latency")?;
    let latency = value(hist, &format!("Average{mode}Milliseconds"))?
        .parse::<f64>()
        .map_err(|_| "Нет показателя задержки.")?;
    if !latency.is_finite() || latency < 0.0 {
        return Err("Некорректная задержка.".into());
    }
    let mut p95 = String::new();
    for bucket in hist.children().filter(|n| n.has_tag_name("Bucket")) {
        if value(bucket, "Percentile")?.parse::<f64>() == Ok(95.0) {
            let time = value(bucket, &format!("{mode}Milliseconds"))?
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && *v >= 0.0)
                .ok_or("Недостоверная задержка P95.")?;
            p95 = format!(" · P95 {time:.3} мс");
            break;
        }
    }
    Ok(format!(
        "{label}: {:.1} МиБ/с · {:.0} IOPS · {:.3} мс{p95}",
        bytes as f64 / 1048576.0 / duration,
        ops as f64 / duration,
        latency
    ))
}
fn options(input: &str) -> Result<(&Path, u64, u32, u32), String> {
    let parts: Vec<_> = input.split('|').map(str::trim).collect();
    let path = Path::new(parts[0].trim_matches('"'));
    match parts.as_slice() {
        [_] => Ok((path, 256, 5, 1)),
        [_, size, seconds, repeats] => {
            let size = size
                .parse()
                .ok()
                .filter(|n| matches!(n, 256 | 1024 | 4096))
                .ok_or("Размер файла — 256, 1024 или 4096 МиБ.")?;
            let seconds = seconds
                .parse()
                .ok()
                .filter(|n| (1..=10).contains(n))
                .ok_or("Укажите 1–10 секунд.")?;
            let repeats = repeats
                .parse()
                .ok()
                .filter(|n| (1..=3).contains(n))
                .ok_or("Укажите 1–3 прохода.")?;
            Ok((path, size, seconds, repeats))
        }
        _ => Err(r"Введите путь или путь|МиБ|секунды|проходы.".into()),
    }
}
pub(super) fn benchmark(action: &str, input: &str, ctx: &Context) -> Report {
    let (root, size, seconds, repeats) = options(input)?;
    files::folder(root, false)?;
    if free_space(root)? < (size + 1024) * 1024 * 1024 {
        return Err(format!(
            "Требуется не менее {} МиБ свободного места.",
            size + 1024
        ));
    }
    let (_lock, binary) = verified_binary(ctx)?;
    let path = root.join(format!("x2-test-{}-{}.tmp", std::process::id(), stamp()));
    let mut open = OpenOptions::new();
    open.create_new(true).read(true).write(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Allow DiskSpd to read/write the owned file but prevent renames throughout the run.
        open.share_mode(3);
    }
    let mut f = open.open(&path).map_err(io)?;
    let cleanup = TestFile(path.clone());
    let mut block = vec![0u8; 1048576];
    for (i, b) in block.iter_mut().enumerate() {
        *b = (i.wrapping_mul(1337) ^ (i >> 6)) as u8;
    }
    let result = (|| -> Report {
        for _ in 0..size {
            check(ctx)?;
            f.write_all(&block).map_err(io)?;
        }
        check(ctx)?;
        f.sync_all().map_err(io)?;
        let mut report = vec![format!(
            "DiskSpd 2.3 · {size} МиБ · {seconds} с на замер · прямой ввод-вывод"
        )];
        for (profile, bytes, queue) in [
            ("seq", 1048576, 1),
            ("seq", 1048576, 8),
            ("random", 4096, 1),
            ("random", 4096, 32),
        ] {
            if action != "all" && profile != action {
                continue;
            }
            report.push(format!(
                "\n{} · {} · очередь {queue}",
                if profile == "seq" {
                    "Последовательно"
                } else {
                    "Случайно"
                },
                files::bytes(bytes)
            ));
            for pass in 1..=repeats {
                if repeats > 1 {
                    report.push(format!("Проход {pass}/{repeats}"));
                }
                for write in [false, true] {
                    check(ctx)?;
                    if free_space(root)? < 128 * 1024 * 1024 {
                        return Err("На диске заканчивается место.".into());
                    }
                    files::verified_path(&path)?;
                    let mut cmd = Command::new(&binary);
                    cmd.current_dir(command::system_dir()?)
                        .arg(format!("-b{bytes}"))
                        .arg(format!("-o{queue}"))
                        .arg(format!("-d{seconds}"))
                        .args(["-t1", "-W0", "-C0", "-Su", "-L", "-Rxml", "-n"]);
                    if profile == "random" {
                        cmd.arg("-r4K");
                    }
                    if write {
                        cmd.args(["-w100", "-Z16M"]);
                    } else {
                        cmd.arg("-w0");
                    }
                    let xml = command::execute(cmd.arg(&path), ctx, 30, false)?;
                    report.push(measurement(&xml, &path.to_string_lossy(), bytes, write)?);
                }
            }
        }
        check(ctx)?;
        Ok(report.join("\n"))
    })();
    drop(f);
    drop(cleanup);
    if path.exists() {
        return Err(format!(
            "Не удалось убрать временный файл {}. {}",
            path.display(),
            result.unwrap_or_else(|e| e)
        ));
    }
    result
}

#[cfg(windows)]
pub(super) fn smoke(ctx: &Context) -> Report {
    let (_lock, binary) = verified_binary(ctx)?;
    let path = ctx.data.join("read only test.tmp");
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&path)
        .map_err(io)?;
    file.write_all(&vec![0; 4 * 1024 * 1024]).map_err(io)?;
    file.sync_all().map_err(io)?;
    drop(file);
    let mut cmd = Command::new(binary);
    cmd.current_dir(command::system_dir()?).args([
        "-b4096", "-o1", "-d1", "-t1", "-W0", "-C0", "-Su", "-L", "-Rxml", "-n", "-w0",
    ]);
    let xml = command::execute(cmd.arg(&path), ctx, 15, false)?;
    measurement(&xml, &path.to_string_lossy(), 4096, false)?;
    Ok("DiskSpd 2.3 · чтение 4 КиБ, 1 с, результат XML проверен.".into())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nvme_counters() {
        let mut page = [0u8; 512];
        assert!(nvme_report(&page).is_none());
        page[1..3].copy_from_slice(&313u16.to_le_bytes());
        page[160..176].copy_from_slice(&(1u128 << 72).to_le_bytes());
        let text = nvme_report(&page).unwrap();
        assert!(text.contains("40 °C") && text.contains(&(1u128 << 72).to_string()));
        assert!(nvme_report(&page[..120]).is_none());
    }
    #[test]
    fn disk_options_are_bounded() {
        assert_eq!(options("folder").unwrap(), (Path::new("folder"), 256, 5, 1));
        assert_eq!(
            options("folder | 4096 | 10 | 3").unwrap(),
            (Path::new("folder"), 4096, 10, 3)
        );
        for value in [
            "a|128|1|1",
            "a|256|0|1",
            "a|256|1|4",
            "a|256|1|1|more",
            "a|256|11|1",
        ] {
            assert!(options(value).is_err());
        }
    }
    #[test]
    fn diskspd_23_histogram_attributes_and_profile_are_supported() {
        let xml = r#"<Results><Profile><TimeSpans><TimeSpan><Duration>5</Duration></TimeSpan></TimeSpans></Profile>
        <TimeSpan><TestTimeSeconds>1.0</TestTimeSeconds>
        <Latency ReadHistoBuckets="10" WriteHistoBuckets="0" TotalHistoBuckets="10">
        <AverageReadMilliseconds>0.061</AverageReadMilliseconds>
        <Bucket><Percentile>95.00</Percentile><ReadMilliseconds>0.103</ReadMilliseconds></Bucket>
        </Latency><Thread><Target><Path>D:\A &amp; B\check.tmp</Path><ReadBytes>40960</ReadBytes><ReadCount>10</ReadCount><WriteCount>0</WriteCount></Target></Thread></TimeSpan></Results>"#;
        let path = r"D:\A & B\check.tmp";
        let result = measurement(xml, path, 4096, false).unwrap();
        assert!(result.contains("P95 0.103"));
        let write = xml
            .replace("Write", "Temp")
            .replace("Read", "Write")
            .replace("Temp", "Read");
        assert!(
            measurement(&write, path, 4096, true)
                .unwrap()
                .contains("P95 0.103")
        );
        assert!(measurement(&format!("<!DOCTYPE Results>{xml}"), path, 4096, false).is_err());
        assert!(
            measurement(
                &xml.replace("</Latency>", "</Latency><Latency/>"),
                path,
                4096,
                false
            )
            .is_err()
        );
    }
    #[test]
    fn diskspd_rejects_mixed_and_foreign_results() {
        let data = "<TimeSpan><TestTimeSeconds>5</TestTimeSeconds><Thread><Target><Path>disk</Path><ReadBytes>40960</ReadBytes><ReadCount>10</ReadCount><WriteCount>0</WriteCount></Target></Thread><Latency><AverageReadMilliseconds>0.15</AverageReadMilliseconds></Latency></TimeSpan>";
        assert!(measurement(data, "disk", 4096, false).is_ok());
        let p=data.replace("</Latency>","<Bucket><Percentile>95.0</Percentile><ReadMilliseconds>0.431</ReadMilliseconds></Bucket></Latency>");
        assert!(
            measurement(&p, "disk", 4096, false)
                .unwrap()
                .contains("P95 0.431")
        );
        assert!(measurement(&p.replace("0.431", "NaN"), "disk", 4096, false).is_err());
        assert!(measurement(&data.repeat(2), "disk", 4096, false).is_err());
        assert!(measurement(data, "file", 4096, false).is_err());
        assert!(measurement(data, "disk", 8192, false).is_err());
        assert!(measurement(&data.replace("Count>0", "Count>2"), "disk", 4096, false).is_err());
        let mixed = data.replace("</Target>", "<WriteBytes>4096</WriteBytes></Target>");
        assert!(measurement(&mixed, "disk", 4096, false).is_err());
        assert!(measurement(&mixed.replace(">4096<", ">0<"), "disk", 4096, false).is_ok());
    }
}
