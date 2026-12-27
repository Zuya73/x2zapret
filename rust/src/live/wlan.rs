//! Windows WLAN: inspect only current associations, never request an active scan.
use crate::api::{Context, Report};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::{
    Win32::{Foundation::HANDLE, NetworkManagement::WiFi::*},
    core::GUID,
};

struct Client(HANDLE);
impl Drop for Client {
    fn drop(&mut self) {
        unsafe {
            WlanCloseHandle(self.0, null());
        }
    }
}
struct Owned(*mut c_void);
impl Drop for Owned {
    fn drop(&mut self) {
        unsafe {
            WlanFreeMemory(self.0);
        }
    }
}

fn check(code: u32) -> Result<(), String> {
    match code {
        0 => Ok(()),
        5 => Err(
            "Windows ограничила доступ. Проверьте разрешения на местоположение для приложений."
                .into(),
        ),
        _ => Err(format!(
            "WLAN · {}",
            std::io::Error::from_raw_os_error(code as i32)
        )),
    }
}
impl Client {
    fn open() -> Result<Self, String> {
        let mut handle = null_mut();
        check(unsafe { WlanOpenHandle(WLAN_API_VERSION_2_0, null(), &mut 0, &mut handle) })?;
        if handle.is_null() {
            return Err("Нет доступа к службе WLAN.".into());
        }
        Ok(Self(handle))
    }

    fn query(&self, id: &GUID, opcode: WLAN_INTF_OPCODE) -> Result<(Owned, usize), String> {
        let mut data = null_mut();
        let mut size = 0;
        check(unsafe {
            WlanQueryInterface(self.0, id, opcode, null(), &mut size, &mut data, null_mut())
        })?;
        if data.is_null() {
            return Err("Нет данных WLAN.".into());
        }
        Ok((Owned(data), size as usize))
    }

    fn current(&self, id: &GUID) -> Result<WLAN_CONNECTION_ATTRIBUTES, String> {
        let (data, len) = self.query(id, wlan_intf_opcode_current_connection)?;
        if len < size_of::<WLAN_CONNECTION_ATTRIBUTES>() {
            return Err("Неполные данные WLAN.".into());
        }
        // The current-connection opcode returns a fixed-size structure with inline arrays.
        Ok(unsafe { data.0.cast::<WLAN_CONNECTION_ATTRIBUTES>().read_unaligned() })
    }
    fn channel(&self, id: &GUID) -> Option<u32> {
        let (data, len) = self.query(id, wlan_intf_opcode_channel_number).ok()?;
        if len < 4 {
            return None;
        }
        let channel = unsafe { data.0.cast::<u32>().read_unaligned() };
        (channel > 0).then_some(channel)
    }
    fn access_point(
        &self,
        id: &GUID,
        connection: &WLAN_CONNECTION_ATTRIBUTES,
    ) -> Option<(i32, u32)> {
        let info = &connection.wlanAssociationAttributes;
        if !(1..=32).contains(&info.dot11Ssid.uSSIDLength) {
            return None;
        }
        let mut list = null_mut();
        // Limit the cache query by connected SSID, BSS type and security, then match the exact BSSID.
        unsafe {
            check(WlanGetNetworkBssList(
                self.0,
                id,
                &info.dot11Ssid,
                info.dot11BssType,
                connection.wlanSecurityAttributes.bSecurityEnabled,
                null(),
                &mut list,
            ))
            .ok()?;
            if list.is_null() {
                return None;
            }
            let _guard = Owned(list.cast());
            let bytes = (*list).dwTotalSize as usize;
            let count = (*list).dwNumberOfItems as usize;
            let offset = std::mem::offset_of!(WLAN_BSS_LIST, wlanBssEntries);
            if count > bytes.saturating_sub(offset) / size_of::<WLAN_BSS_ENTRY>() {
                return None;
            }
            let entries = (&raw const (*list).wlanBssEntries).cast::<WLAN_BSS_ENTRY>();
            for i in 0..count {
                let item = entries.add(i);
                if (*item).dot11Bssid == info.dot11Bssid {
                    return Some(((*item).lRssi, (*item).ulChCenterFrequency));
                }
            }
        }
        None
    }

    fn sample(&self) -> Report {
        let mut list = null_mut();
        unsafe {
            check(WlanEnumInterfaces(self.0, null(), &mut list))?;
            if list.is_null() {
                return Err("Нет интерфейсов Wi-Fi.".into());
            }
            let _guard = Owned(list.cast());
            let count = (*list).dwNumberOfItems as usize;
            let interfaces = (&raw const (*list).InterfaceInfo).cast::<WLAN_INTERFACE_INFO>();
            let mut rows = Vec::new();
            for index in 0..count.min(64) {
                let adapter = &*interfaces.add(index);
                if adapter.isState != wlan_interface_state_connected {
                    continue;
                }
                let id = &adapter.InterfaceGuid;
                let connection = self.current(id)?;
                let a = connection.wlanAssociationAttributes;
                let channel = self
                    .channel(id)
                    .map(|v| v.to_string())
                    .unwrap_or("—".into());
                let (rssi, freq) = self
                    .access_point(id, &connection)
                    .map(|(r, f)| {
                        (
                            if r < 0 {
                                format!("{r} дБм")
                            } else {
                                "—".into()
                            },
                            if f > 0 {
                                format!("{} МГц", f as f64 / 1000.)
                            } else {
                                "—".into()
                            },
                        )
                    })
                    .unwrap_or(("—".into(), "—".into()));
                rows.push(format!("Адаптер {} · сигнал {}% ({rssi}) · канал {channel} · {freq}\nПриём {:.1} Мбит/с · отдача {:.1} Мбит/с{}",
                    index+1,a.wlanSignalQuality,a.ulRxRate as f64/1000.,a.ulTxRate as f64/1000.,
                    if a.wlanSignalQuality<45{" · слабый сигнал, сравните ближе к роутеру"}else{""}));
            }
            if rows.is_empty() {
                return Err("Активное подключение Wi-Fi не найдено.".into());
            }
            Ok(rows.join("\n"))
        }
    }
}

pub(super) fn report(watch: bool, ctx: &Context) -> Report {
    let client = Client::open()?;
    let began = Instant::now();
    let mut report = String::from(
        "Показана скорость линии Wi-Fi, а не интернета. Прочерк — нет данных драйвера.\n",
    );
    for i in 0..if watch { 13 } else { 1 } {
        while began.elapsed() < Duration::from_secs(i * 5) && !ctx.cancelled() {
            std::thread::sleep(Duration::from_millis(100));
        }
        if ctx.cancelled() {
            report.push_str("Наблюдение остановлено.");
            break;
        }
        match client.sample() {
            Ok(line) => report.push_str(&format!("\n+{} с · {line}\n", began.elapsed().as_secs())),
            Err(error) if i == 0 => return Err(error),
            Err(error) => {
                report.push_str(&format!("\n+{} с · {error}\n", began.elapsed().as_secs()))
            }
        }
    }
    Ok(report)
}
