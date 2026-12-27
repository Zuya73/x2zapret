use crate::api::Report;
use std::ptr::{null_mut, read_volatile};
use windows_sys::Win32::Media::Audio::*;

pub(super) fn tone(left: bool) -> Report {
    let bytes = super::metrics::tone(left);
    // Synchronous playback keeps the entire in-memory RIFF buffer alive until WinMM returns.
    let played = unsafe {
        PlaySoundW(
            bytes.as_ptr().cast(),
            null_mut(),
            SND_MEMORY | SND_NODEFAULT | SND_SYNC,
        )
    };
    if played == 0 {
        return Err("Проверьте устройство вывода звука Windows.".into());
    }
    Ok(format!(
        "Сигнал направлен в {} канал. Если слышны оба канала, проверьте настройки монозвука.",
        if left { "левый" } else { "правый" }
    ))
}

const N: usize = 2205; // 50 ms, mono, signed PCM.
const HEADER: u32 = size_of::<WAVEHDR>() as u32;

#[repr(C, align(8))]
struct Block {
    header: WAVEHDR,
    data: [i16; N],
}

pub(super) struct Mic {
    input: HWAVEIN,
    blocks: Vec<*mut Block>,
    pub peak: f64,
    pub current: f64,
    pub samples: usize,
    pub levels: super::quality::Levels,
}

fn check(code: u32) -> Result<(), String> {
    if code != 0 {
        Err(format!(
            "Микрофон недоступен. Проверьте устройство по умолчанию и разрешение на запись. Код WinMM {code}."
        ))
    } else {
        Ok(())
    }
}

impl Mic {
    pub fn open() -> Result<Self, String> {
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: 1,
            nSamplesPerSec: 44100,
            nAvgBytesPerSec: 88200,
            nBlockAlign: 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        unsafe {
            let mut handle = null_mut();
            check(waveInOpen(
                &mut handle,
                WAVE_MAPPER,
                &format,
                0,
                0,
                CALLBACK_NULL,
            ))?;
            let mut mic = Self {
                input: handle,
                blocks: Vec::with_capacity(6),
                peak: 0.,
                current: 0.,
                samples: 0,
                levels: Default::default(),
            };
            for _ in 0..6 {
                // Addresses are stable while the driver owns the queued header and its sample buffer.
                let block = Box::into_raw(Box::new(Block {
                    header: WAVEHDR::default(),
                    data: [0; N],
                }));
                let h = &raw mut (*block).header;
                (*h).lpData = (&raw mut (*block).data).cast();
                (*h).dwBufferLength = (N * 2) as u32;
                let result = waveInPrepareHeader(handle, h, HEADER);
                if result != 0 {
                    drop(Box::from_raw(block));
                    check(result)?;
                }
                mic.blocks.push(block);
                check(waveInAddBuffer(handle, h, HEADER))?;
            }
            check(waveInStart(handle))?;
            Ok(mic)
        }
    }

    pub fn poll(&mut self) -> Result<(), String> {
        let mut peak = None;
        for &block in &self.blocks {
            unsafe {
                let h = &raw mut (*block).header;
                // Block is 8-byte aligned. dwFlags is 32-bit aligned even in WinMM's packed header.
                if read_volatile(&raw const (*h).dwFlags) & WHDR_DONE == 0 {
                    continue;
                }
                let n = ((*h).dwBytesRecorded as usize / 2).min(N);
                let samples = &(*block).data;
                peak = peak.max(super::metrics::pcm_peak(&samples[..n]));
                self.levels.push(&samples[..n]);
                self.samples += n;
                check(waveInAddBuffer(self.input, h, HEADER))?;
            }
        }
        if let Some(value) = peak {
            self.current = 100. * value as f64 / 32768.;
            self.peak = self.peak.max(self.current);
        }
        Ok(())
    }
}
impl Drop for Mic {
    fn drop(&mut self) {
        unsafe {
            waveInReset(self.input);
            for block in self.blocks.drain(..) {
                // If a faulty driver refuses to release a buffer it must never see freed memory.
                if waveInUnprepareHeader(self.input, &raw mut (*block).header, HEADER) == 0 {
                    let mut block = Box::from_raw(block);
                    block.data.fill(0);
                }
            }
            waveInClose(self.input);
        }
    }
}

pub(super) fn devices() -> Report {
    let mut list = vec!["Звуковые устройства Windows · WinMM".to_string()];
    fn name(buf: [u16; 32]) -> String {
        String::from_utf16_lossy(&buf[..buf.iter().position(|v| *v == 0).unwrap_or(buf.len())])
    }
    // Devices are enumerated by index, without opening a stream.
    unsafe {
        for i in 0..waveInGetNumDevs().min(128) {
            let mut d = WAVEINCAPSW::default();
            if waveInGetDevCapsW(i as usize, &mut d, size_of::<WAVEINCAPSW>() as u32) == 0 {
                let channels = d.wChannels;
                list.push(format!(
                    "Вход {} · {} · каналов {channels}",
                    i + 1,
                    name(d.szPname)
                ));
            }
        }
        for i in 0..waveOutGetNumDevs().min(128) {
            let mut d = WAVEOUTCAPSW::default();
            if waveOutGetDevCapsW(i as usize, &mut d, size_of::<WAVEOUTCAPSW>() as u32) == 0 {
                let channels = d.wChannels;
                list.push(format!(
                    "Выход {} · {} · каналов {channels}",
                    i + 1,
                    name(d.szPname)
                ));
            }
        }
    }
    if list.len() == 1 {
        list.push("Нет доступных устройств WinMM.".into());
    }
    Ok(list.join("\n"))
}
