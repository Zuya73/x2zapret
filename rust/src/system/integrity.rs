//! Limited write + readback through a single exclusive handle, with no user file as target.
use super::{Context, Report, check, files, io, stamp};
use std::fs::OpenOptions;
use std::io::{Read, Seek, Write};
use std::path::Path;

fn parse(input: &str) -> Result<(&Path, usize), String> {
    let (root, size) = input.split_once('|').unwrap_or((input, "64"));
    let root = Path::new(root.trim().trim_matches('"'));
    if !root.is_absolute() {
        return Err("Укажите полный путь к существующей локальной папке.".into());
    }
    let mib = size
        .trim()
        .parse::<usize>()
        .ok()
        .filter(|v| matches!(v, 64 | 256 | 1024))
        .ok_or("Укажите папку или папку|МиБ. Доступно 64, 256 или 1024 МиБ.".to_string())?;
    Ok((root, mib))
}
fn fill(bytes: &mut [u8], block: usize) {
    // Put the block number into every pattern, so swapped blocks fail verification too.
    for (n, chunk) in bytes.as_chunks_mut::<8>().0.iter_mut().enumerate() {
        let value = (((block as u64) << 32) | n as u64).wrapping_mul(0x9e3779b97f4a7c15);
        chunk.copy_from_slice(&value.to_le_bytes());
    }
}
const MIB: usize = 1024 * 1024;
fn cycle<T: Read + Write + Seek>(
    file: &mut T,
    mib: usize,
    ctx: &Context,
    flush: impl FnOnce(&mut T) -> std::io::Result<()>,
) -> Report {
    let mut expected = vec![0; MIB];
    let mut read = vec![0; MIB];
    for i in 0..mib {
        check(ctx)?;
        fill(&mut expected, i);
        file.write_all(&expected).map_err(io)?;
    }
    check(ctx)?;
    flush(file).map_err(io)?;
    check(ctx)?;
    file.rewind().map_err(io)?;
    for i in 0..mib {
        check(ctx)?;
        file.read_exact(&mut read).map_err(io)?;
        fill(&mut expected, i);
        if read != expected {
            let at = read
                .iter()
                .zip(&expected)
                .position(|(a, b)| a != b)
                .unwrap_or_default();
            return Err(format!(
                "Обнаружено расхождение на смещении {} байт. Остановите нагрузку и проверьте резервные копии. Причина может быть в памяти, соединении или накопителе.",
                i * MIB + at
            ));
        }
    }
    // The final read may have blocked while Esc was pressed.
    check(ctx)?;
    Ok(format!(
        "Записано и повторно прочитано {mib} МиБ. Все байты совпали.\nПроверен временный файл. Windows может использовать кэш. Проверка не оценивает всё пространство накопителя."
    ))
}
pub(super) fn run(input: &str, ctx: &Context) -> Report {
    let (root, mib) = parse(input)?;
    files::folder(root, false)?;
    if super::storage::free_space(root)? < ((mib + 1024) * MIB) as u64 {
        return Err("Недостаточно места. После записи должен остаться минимум 1 ГиБ.".into());
    }
    probe(root, mib, ctx)
}
pub(super) fn probe(root: &Path, mib: usize, ctx: &Context) -> Report {
    check(ctx)?;
    let path = root.join(format!("x2-check-{}-{}.tmp", std::process::id(), stamp()));
    let mut opt = OpenOptions::new();
    opt.read(true).write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_DELETE_ON_CLOSE also covers an interrupted client process.
        opt.share_mode(0).custom_flags(0x0400_0000);
    }
    let mut file = opt.open(&path).map_err(io)?;
    #[cfg(not(windows))]
    std::fs::remove_file(&path).map_err(io)?;
    let result = cycle(&mut file, mib, ctx, |f| f.sync_all());
    drop(file);
    if path.try_exists().map_err(io)? {
        return Err(format!(
            "Не удалось удалить тестовый файл {}",
            path.display()
        ));
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    fn context() -> Context {
        Context {
            data: Default::default(),
            bundle: Default::default(),
            cancel: Default::default(),
            confirmed: true,
        }
    }
    #[test]
    fn valid_and_invalid_sizes() {
        let folder = std::env::temp_dir();
        assert_eq!(parse(&folder.to_string_lossy()).unwrap().1, 64);
        for size in ["0", "-1", "64|1", "512", "4096", "n/a"] {
            assert!(parse(&format!("{}|{size}", folder.display())).is_err());
        }
        assert!(parse("../tmp").is_err());
    }
    #[test]
    fn cancellation_during_final_disk_io_never_returns_success() {
        use std::{io::Cursor, sync::atomic::Ordering};
        struct FakeDisk<'a>(Cursor<Vec<u8>>, &'a Context, bool);
        impl Read for FakeDisk<'_> {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                let read = self.0.read(buf)?;
                self.1.cancel.store(true, Ordering::Release);
                Ok(read)
            }
        }
        impl Write for FakeDisk<'_> {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                if self.2 {
                    self.1.cancel.store(true, Ordering::Release);
                }
                self.0.write(buf)
            }
            fn flush(&mut self) -> std::io::Result<()> {
                self.0.flush()
            }
        }
        impl Seek for FakeDisk<'_> {
            fn seek(&mut self, pos: std::io::SeekFrom) -> std::io::Result<u64> {
                self.0.seek(pos)
            }
        }
        for cancel_on_write in [true, false] {
            let ctx = context();
            let mut disk = FakeDisk(Cursor::new(Vec::new()), &ctx, cancel_on_write);
            let result = cycle(&mut disk, 1, &ctx, |_| {
                assert!(!cancel_on_write, "cancelled write reached sync_all");
                Ok(())
            });
            assert!(result.unwrap_err().contains("отменена"));
        }
    }

    #[test]
    fn detects_corruption_cancellation_and_file_leaks() {
        let mut f = std::io::Cursor::new(Vec::new());
        let c = context();
        let err = cycle(&mut f, 2, &c, |file| {
            file.get_mut()[MIB + 3] ^= 1;
            Ok(())
        })
        .unwrap_err();
        assert!(err.contains("1048579"));
        let dir = std::env::temp_dir().join(format!("x2-disk-check-{}", stamp()));
        std::fs::create_dir(&dir).unwrap();
        let data = dir.join("keep.txt");
        std::fs::write(&data, b"keep").unwrap();
        probe(&dir, 1, &c).unwrap();
        c.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(probe(&dir, 1, &c).is_err());
        assert_eq!(std::fs::read(data).unwrap(), b"keep");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
