//! Windows WLAN: inspect only current associations, never request an active scan.
use crate::api::{Context, Report};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::{
    Win32::{Foundation::HANDLE, NetworkManagement::WiFi::*},
    core::GUID,
};

// WLAN is an optional component on Windows Server. Avoid a load-time dependency.
use windows_sys::{
    Win32::{
        Foundation::{FreeLibrary, HMODULE},
        System::LibraryLoader::{
            GetModuleHandleW, GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
        },
    },
    core::w,
};
struct Library(HMODULE);
impl Drop for Library {
    fn drop(&mut self) {
        unsafe {
            FreeLibrary(self.0);
        }
    }
}
macro_rules! wlan {
 ($n:ident($($arg:ident:$t:ty),* $(,)?) -> $ret:ty,$fail:expr) => {
 #[allow(non_snake_case)]
 unsafe fn $n($($arg:$t),*)->$ret { unsafe {
 let module=GetModuleHandleW(w!("wlanapi.dll"));
 if module.is_null(){return $fail;}
 let Some(address)=GetProcAddress(module,concat!(stringify!($n),"\0").as_ptr())else{return $fail;};
 let f:unsafe extern "system" fn($($t),*)->$ret=std::mem::transmute(address);
 f($($arg),*)
 } }
 };
}
wlan!(WlanCloseHandle(a: HANDLE, b: *const c_void) -> u32, 127);
wlan!(WlanFreeMemory(a: *const c_void) -> (), Default::default());
wlan!(
    WlanOpenHandle(a: u32, b: *const c_void, c: *mut u32, d: *mut HANDLE) -> u32,
    127
);
wlan!(
    WlanQueryInterface(
        a: HANDLE,
        b: *const GUID,
        c: WLAN_INTF_OPCODE,
        d: *const c_void,
        e: *mut u32,
        f: *mut *mut c_void,
        g: *mut WLAN_OPCODE_VALUE_TYPE,
    ) -> u32,
    127
);
wlan!(
    WlanEnumInterfaces(a: HANDLE, b: *const c_void, c: *mut *mut WLAN_INTERFACE_INFO_LIST) -> u32,
    127
);
wlan!(
    WlanGetNetworkBssList(
        a: HANDLE,
        b: *const GUID,
        c: *const DOT11_SSID,
        d: DOT11_BSS_TYPE,
        e: i32,
        f: *const c_void,
        g: *mut *mut WLAN_BSS_LIST,
    ) -> u32,
    127
);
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
            let mut failures = Vec::new();
            for index in 0..count.min(64) {
                let adapter = &*interfaces.add(index);
                if adapter.isState != wlan_interface_state_connected {
                    continue;
                }
                let id = &adapter.InterfaceGuid;
                let connection = match self.current(id) {
                    Ok(value) => value,
                    Err(error) => {
                        failures.push((index + 1, error));
                        continue;
                    }
                };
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
                return Err(failures
                    .into_iter()
                    .next()
                    .map(|(_, reason)| reason)
                    .unwrap_or_else(|| "Активное подключение Wi-Fi не найдено.".into()));
            }
            rows.extend(
                failures
                    .into_iter()
                    .map(|(index, reason)| format!("Адаптер {index} · {reason}")),
            );
            Ok(rows.join("\n"))
        }
    }
}

pub(super) fn report(watch: bool, ctx: &Context) -> Report {
    let dll =
        unsafe { LoadLibraryExW(w!("wlanapi.dll"), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if dll.is_null() {
        return Err("Нет доступа к службе WLAN.".into());
    }
    let _library = Library(dll);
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
