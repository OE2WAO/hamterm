//! PTT über die GPIO-Pins CM108-kompatibler USB-Soundkarten (C-Media CM108,
//! CM108AH/B, CM109, CM119, SSS1621/1623, AIOC).
//!
//! Der Chip hat neben dem Ton eine HID-Schnittstelle; ein Ausgabebericht
//! `00 00 <Pegel> <Richtung> 00` (Berichtsnummer 0, dann HID_OR0..OR3)
//! schaltet die GPIO-Pins. Die meisten Interfaces legen die PTT auf GPIO 3.
//!
//! Achtung: Der Chip hält den zuletzt gesetzten Zustand. Endet hamterm, ohne
//! die PTT auszuschalten (Absturz), bleibt der Sender getastet, bis das
//! Gerät vom USB getrennt wird. Daher wird die PTT beim Öffnen und im
//! `Drop` ausdrücklich ausgeschaltet.

use std::io;

use super::ptt::Ptt;

/// HID-Gerät mit GPIO-Pins für die PTT.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct HidPttDevice {
    /// Kennung zum Speichern (Windows: Gerätepfad, Linux: `HID_PHYS`, also
    /// die USB-Buchse); bleibt gleich, solange das Gerät an derselben Buchse
    /// steckt.
    pub id: String,
    /// Anzeigename, z. B. „USB PnP Sound Device“.
    pub name: String,
}

/// Höchste GPIO-Nummer (CM119 hat 8 Pins, CM108 4).
pub const CM108_GPIO_MAX: u8 = 8;

/// Vorgabe: GPIO 3, wie bei fast allen Interfaces.
pub const CM108_GPIO_DEFAULT: u8 = 3;

/// Hersteller und Produkt mit CM108-kompatiblen GPIO-Pins.
pub fn is_cm108_compatible(vendor: u16, product: u16) -> bool {
    match vendor {
        // C-Media (CM108, CM108AH/B, CM109, CM119, CM119A/B).
        0x0d8c => true,
        // SSS1621, SSS1623.
        0x0c76 => matches!(product, 0x1605 | 0x1607 | 0x160b),
        // AIOC (All-In-One-Cable) auf der gemeinsamen Kennung von pid.codes.
        0x1209 => product == 0x7388,
        _ => false,
    }
}

/// Ausgabebericht für GPIO `gpio` (1 bis 8): nur dieser Pin wird Ausgang,
/// Pegel hoch beim Senden.
pub fn cm108_report(gpio: u8, on: bool) -> [u8; 5] {
    let bit = 1u8 << (gpio.clamp(1, CM108_GPIO_MAX) - 1);
    [0x00, 0x00, if on { bit } else { 0 }, bit, 0x00]
}

/// Schreibzugang zum HID-Gerät, damit Tests ohne Gerät laufen.
pub(crate) trait HidOut: Send {
    fn write_report(&mut self, report: &[u8; 5]) -> io::Result<()>;
}

struct Cm108Ptt<H: HidOut> {
    dev: H,
    gpio: u8,
}

impl<H: HidOut> Ptt for Cm108Ptt<H> {
    fn set(&mut self, on: bool) -> io::Result<()> {
        self.dev.write_report(&cm108_report(self.gpio, on))
    }
}

impl<H: HidOut> Drop for Cm108Ptt<H> {
    fn drop(&mut self) {
        let _ = self.set(false);
    }
}

/// PTT über `dev`; ist danach aus.
pub(crate) fn build_cm108<H: HidOut + 'static>(dev: H, gpio: u8) -> io::Result<Box<dyn Ptt>> {
    if !(1..=CM108_GPIO_MAX).contains(&gpio) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("GPIO {gpio} ungültig (1 bis {CM108_GPIO_MAX})"),
        ));
    }
    let mut p = Cm108Ptt { dev, gpio };
    p.set(false)?;
    Ok(Box::new(p))
}

/// Öffnet die PTT am Gerät `id` (aus [`list_cm108_devices`]) und schaltet sie aus.
pub(crate) fn open_cm108(id: &str, gpio: u8) -> io::Result<Box<dyn Ptt>> {
    build_cm108(sys::open(id.trim())?, gpio)
}

/// CM108-kompatible Geräte, nach Namen sortiert; bei Fehlern leer. Gleiche
/// Namen bekommen „#2“, „#3“ … angehängt.
pub fn list_cm108_devices() -> Vec<HidPttDevice> {
    let mut list = sys::list();
    list.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
    number_duplicates(&mut list);
    list
}

fn number_duplicates(list: &mut [HidPttDevice]) {
    let names: Vec<String> = list.iter().map(|d| d.name.clone()).collect();
    for (i, d) in list.iter_mut().enumerate() {
        let n = names[..i].iter().filter(|x| **x == names[i]).count();
        if n > 0 {
            d.name = format!("{} #{}", d.name, n + 1);
        }
    }
}

/// Fehlertext zum Öffnen der CM108-PTT.
pub(crate) fn cm108_open_error(e: &io::Error, unix: bool) -> String {
    match e.kind() {
        io::ErrorKind::NotFound => {
            "CM108-Gerät nicht gefunden – angeschlossen? Nach dem Umstecken \
             an eine andere USB-Buchse das Gerät unter PORTS neu wählen"
                .into()
        }
        io::ErrorKind::PermissionDenied if unix => {
            "Keine Berechtigung für das CM108-Gerät – USB-Stecker einmal ab- und wieder anstecken \
             (die udev-Regel von hamterm greift erst danach)"
                .into()
        }
        io::ErrorKind::PermissionDenied | io::ErrorKind::ResourceBusy => {
            "CM108-Gerät ist belegt – nutzt ein anderes Programm die PTT?".into()
        }
        io::ErrorKind::Unsupported => "CM108-PTT gibt es auf diesem System nicht".into(),
        _ => format!("CM108-Gerät lässt sich nicht öffnen: {e}"),
    }
}

#[cfg(target_os = "linux")]
mod sys {
    //! Linux: `/dev/hidrawN`; Kennung ist `HID_PHYS` aus sysfs.
    use super::{is_cm108_compatible, HidOut, HidPttDevice};
    use std::fs::{self, File, OpenOptions};
    use std::io::{self, Write};
    use std::path::PathBuf;

    struct Entry {
        dev: PathBuf,
        id: String,
        name: String,
    }

    /// Werte aus `uevent`: Hersteller, Produkt, Name, Anschluss.
    pub(super) fn parse_uevent(text: &str) -> Option<(u16, u16, String, String)> {
        let mut ids = None;
        let (mut name, mut phys) = (String::new(), String::new());
        for line in text.lines() {
            if let Some(v) = line.strip_prefix("HID_ID=") {
                let mut it = v.split(':').skip(1);
                let vendor = u32::from_str_radix(it.next()?, 16).ok()?;
                let product = u32::from_str_radix(it.next()?, 16).ok()?;
                ids = Some((u16::try_from(vendor).ok()?, u16::try_from(product).ok()?));
            } else if let Some(v) = line.strip_prefix("HID_NAME=") {
                name = v.trim().to_string();
            } else if let Some(v) = line.strip_prefix("HID_PHYS=") {
                phys = v.trim().to_string();
            }
        }
        let (v, p) = ids?;
        Some((v, p, name, phys))
    }

    fn entries() -> Vec<Entry> {
        let Ok(dir) = fs::read_dir("/sys/class/hidraw") else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for e in dir.flatten() {
            let node = e.file_name().to_string_lossy().into_owned();
            let Ok(text) = fs::read_to_string(e.path().join("device/uevent")) else {
                continue;
            };
            let Some((vendor, product, name, phys)) = parse_uevent(&text) else {
                continue;
            };
            if !is_cm108_compatible(vendor, product) {
                continue;
            }
            let dev = PathBuf::from("/dev").join(&node);
            let id = if phys.is_empty() {
                dev.to_string_lossy().into_owned()
            } else {
                phys
            };
            let name = if name.is_empty() {
                format!("USB-HID {vendor:04x}:{product:04x}")
            } else {
                name
            };
            out.push(Entry { dev, id, name });
        }
        out
    }

    pub(super) fn list() -> Vec<HidPttDevice> {
        entries()
            .into_iter()
            .map(|e| HidPttDevice {
                id: e.id,
                name: e.name,
            })
            .collect()
    }

    pub(super) struct Hidraw(File);

    impl HidOut for Hidraw {
        fn write_report(&mut self, report: &[u8; 5]) -> io::Result<()> {
            // Erstes Byte: Berichtsnummer 0 (Gerät ohne nummerierte Berichte).
            let n = self.0.write(report)?;
            if n < report.len() - 1 {
                return Err(io::Error::other("Bericht unvollständig geschrieben"));
            }
            Ok(())
        }
    }

    pub(super) fn open(id: &str) -> io::Result<Hidraw> {
        let e = entries()
            .into_iter()
            .find(|e| e.id == id || e.dev.to_string_lossy() == id)
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        OpenOptions::new().write(true).open(&e.dev).map(Hidraw)
    }
}

#[cfg(windows)]
mod sys {
    //! Windows: HID-Geräteschnittstellen über SetupAPI; Kennung ist der
    //! Gerätepfad.
    use super::{is_cm108_compatible, HidOut, HidPttDevice};
    use std::io;
    use std::ptr::{null, null_mut};
    use windows_sys::core::GUID;
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
        SetupDiGetDeviceInterfaceDetailW, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT,
        SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W,
    };
    use windows_sys::Win32::Devices::HumanInterfaceDevice::{
        HidD_FreePreparsedData, HidD_GetAttributes, HidD_GetHidGuid, HidD_GetPreparsedData,
        HidD_GetProductString, HidP_GetCaps, HIDD_ATTRIBUTES, HIDP_CAPS, HIDP_STATUS_SUCCESS,
    };
    use windows_sys::Win32::Foundation::{
        CloseHandle, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, WriteFile, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };

    /// Geöffnetes HID-Gerät; schließt im `Drop`.
    pub(super) struct Hid {
        handle: HANDLE,
        /// Länge des Ausgabeberichts samt Berichtsnummer.
        out_len: usize,
    }

    // Der Handle gehört allein diesem Objekt.
    unsafe impl Send for Hid {}

    impl Drop for Hid {
        fn drop(&mut self) {
            // SAFETY: eigener, gültiger Handle.
            unsafe { CloseHandle(self.handle) };
        }
    }

    impl HidOut for Hid {
        fn write_report(&mut self, report: &[u8; 5]) -> io::Result<()> {
            let mut buf = vec![0u8; self.out_len.max(report.len())];
            buf[..report.len()].copy_from_slice(report);
            let mut written = 0u32;
            // SAFETY: Puffer und Zähler leben über den Aufruf hinaus; ohne OVERLAPPED.
            let ok = unsafe {
                WriteFile(
                    self.handle,
                    buf.as_ptr(),
                    buf.len() as u32,
                    &mut written,
                    null_mut(),
                )
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn open_handle(path: &str, access: u32) -> io::Result<HANDLE> {
        let w = wide(path);
        // SAFETY: nullterminierter Pfad; übrige Zeiger null.
        let h = unsafe {
            CreateFileW(
                w.as_ptr(),
                access,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            )
        };
        if h == INVALID_HANDLE_VALUE {
            Err(io::Error::last_os_error())
        } else {
            Ok(h)
        }
    }

    /// Hersteller, Produkt, Länge des Ausgabeberichts und Name; `None`, wenn
    /// das Gerät nicht passt.
    fn probe(path: &str) -> Option<(usize, String)> {
        let h = open_handle(path, 0).ok()?;
        let guard = Hid {
            handle: h,
            out_len: 0,
        };
        let mut attr = HIDD_ATTRIBUTES {
            Size: std::mem::size_of::<HIDD_ATTRIBUTES>() as u32,
            VendorID: 0,
            ProductID: 0,
            VersionNumber: 0,
        };
        // SAFETY: gültiger Handle, Struktur mit gesetzter Größe.
        if !unsafe { HidD_GetAttributes(guard.handle, &mut attr) } {
            return None;
        }
        if !is_cm108_compatible(attr.VendorID, attr.ProductID) {
            return None;
        }
        let mut pre = 0;
        // SAFETY: gültiger Handle; `pre` wird unten freigegeben.
        if !unsafe { HidD_GetPreparsedData(guard.handle, &mut pre) } {
            return None;
        }
        // SAFETY: HIDP_CAPS ist eine reine Datenstruktur.
        let mut caps: HIDP_CAPS = unsafe { std::mem::zeroed() };
        // SAFETY: `pre` stammt von HidD_GetPreparsedData.
        let status = unsafe { HidP_GetCaps(pre, &mut caps) };
        // SAFETY: wie oben, danach nicht mehr verwendet.
        unsafe { HidD_FreePreparsedData(pre) };
        if status != HIDP_STATUS_SUCCESS || usize::from(caps.OutputReportByteLength) < 5 {
            return None;
        }
        let mut buf = [0u16; 128];
        // SAFETY: Puffer mit angegebener Länge in Bytes.
        let named = unsafe {
            HidD_GetProductString(
                guard.handle,
                buf.as_mut_ptr().cast(),
                std::mem::size_of_val(&buf) as u32,
            )
        };
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let name = String::from_utf16_lossy(&buf[..len]).trim().to_string();
        let name = if named && !name.is_empty() {
            name
        } else {
            format!("USB-HID {:04x}:{:04x}", attr.VendorID, attr.ProductID)
        };
        Some((usize::from(caps.OutputReportByteLength), name))
    }

    /// Pfade aller vorhandenen HID-Geräteschnittstellen.
    fn paths() -> Vec<String> {
        let mut guid: GUID = GUID {
            data1: 0,
            data2: 0,
            data3: 0,
            data4: [0; 8],
        };
        // SAFETY: schreibt nur in `guid`.
        unsafe { HidD_GetHidGuid(&mut guid) };
        // SAFETY: gültige GUID, übrige Werte null.
        let set = unsafe {
            SetupDiGetClassDevsW(
                &guid,
                null(),
                null_mut(),
                DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
            )
        };
        if set == -1 {
            return Vec::new();
        }
        let mut out = Vec::new();
        for index in 0.. {
            // SAFETY: reine Datenstruktur, Größe unten gesetzt.
            let mut data: SP_DEVICE_INTERFACE_DATA = unsafe { std::mem::zeroed() };
            data.cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
            // SAFETY: gültige Liste und Struktur.
            if unsafe { SetupDiEnumDeviceInterfaces(set, null(), &guid, index, &mut data) } == 0 {
                break;
            }
            let mut need = 0u32;
            // SAFETY: erster Aufruf nur für die nötige Größe.
            unsafe {
                SetupDiGetDeviceInterfaceDetailW(set, &data, null_mut(), 0, &mut need, null_mut())
            };
            if (need as usize) < std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() {
                continue;
            }
            // u32-Ausrichtung für die Struktur.
            let mut buf = vec![0u32; (need as usize).div_ceil(4)];
            let detail = buf.as_mut_ptr().cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
            // SAFETY: Puffer ist groß genug und ausgerichtet.
            unsafe {
                (*detail).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32
            };
            // SAFETY: Puffer mit `need` Bytes.
            let ok = unsafe {
                SetupDiGetDeviceInterfaceDetailW(set, &data, detail, need, null_mut(), null_mut())
            };
            if ok == 0 {
                continue;
            }
            // SAFETY: DevicePath ist nullterminiert und liegt im Puffer.
            let path = unsafe {
                let p = std::ptr::addr_of!((*detail).DevicePath).cast::<u16>();
                let max = (need as usize - 4) / 2;
                let s = std::slice::from_raw_parts(p, max);
                let len = s.iter().position(|&c| c == 0).unwrap_or(max);
                String::from_utf16_lossy(&s[..len])
            };
            out.push(path);
        }
        // SAFETY: Liste von SetupDiGetClassDevsW.
        unsafe { SetupDiDestroyDeviceInfoList(set) };
        out
    }

    pub(super) fn list() -> Vec<HidPttDevice> {
        paths()
            .into_iter()
            .filter_map(|id| probe(&id).map(|(_, name)| HidPttDevice { id, name }))
            .collect()
    }

    pub(super) fn open(id: &str) -> io::Result<Hid> {
        let path = paths()
            .into_iter()
            .find(|p| p.eq_ignore_ascii_case(id))
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        let (out_len, _) = probe(&path)
            .ok_or_else(|| io::Error::other("Gerät ist kein CM108-kompatibles GPIO-Gerät"))?;
        let handle = open_handle(&path, GENERIC_WRITE)?;
        Ok(Hid { handle, out_len })
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod sys {
    use super::{HidOut, HidPttDevice};
    use std::io;

    pub(super) enum Never {}

    impl HidOut for Never {
        fn write_report(&mut self, _: &[u8; 5]) -> io::Result<()> {
            match *self {}
        }
    }

    pub(super) fn list() -> Vec<HidPttDevice> {
        Vec::new()
    }

    pub(super) fn open(_: &str) -> io::Result<Never> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Fake(Arc<Mutex<Vec<[u8; 5]>>>);

    impl HidOut for Fake {
        fn write_report(&mut self, r: &[u8; 5]) -> io::Result<()> {
            self.0.lock().unwrap().push(*r);
            Ok(())
        }
    }

    #[test]
    fn report_bytes_for_gpio3() {
        assert_eq!(cm108_report(3, true), [0, 0, 0x04, 0x04, 0]);
        assert_eq!(cm108_report(3, false), [0, 0, 0x00, 0x04, 0]);
        assert_eq!(cm108_report(1, true), [0, 0, 0x01, 0x01, 0]);
        assert_eq!(cm108_report(8, true), [0, 0, 0x80, 0x80, 0]);
    }

    #[test]
    fn off_on_open_and_drop() {
        let f = Fake::default();
        let mut p = build_cm108(f.clone(), 3).unwrap();
        p.set(true).unwrap();
        drop(p);
        let log = f.0.lock().unwrap().clone();
        assert_eq!(
            log,
            [
                cm108_report(3, false),
                cm108_report(3, true),
                cm108_report(3, false)
            ]
        );
    }

    #[test]
    fn invalid_gpio_is_rejected_without_writing() {
        for g in [0, 9] {
            let f = Fake::default();
            assert!(build_cm108(f.clone(), g).is_err());
            assert!(f.0.lock().unwrap().is_empty());
        }
    }

    #[test]
    fn compatible_devices() {
        assert!(is_cm108_compatible(0x0d8c, 0x0012));
        assert!(is_cm108_compatible(0x0d8c, 0x013c));
        assert!(is_cm108_compatible(0x0c76, 0x1607));
        assert!(!is_cm108_compatible(0x0c76, 0x0001));
        assert!(is_cm108_compatible(0x1209, 0x7388));
        assert!(!is_cm108_compatible(0x1209, 0x0001));
        assert!(!is_cm108_compatible(0x046d, 0xc52b));
    }

    #[test]
    fn duplicate_names_get_numbers() {
        let d = |id: &str, name: &str| HidPttDevice {
            id: id.into(),
            name: name.into(),
        };
        let mut l = vec![d("a", "X"), d("b", "X"), d("c", "Y"), d("e", "X")];
        number_duplicates(&mut l);
        let names: Vec<_> = l.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(names, ["X", "X #2", "Y", "X #3"]);
    }

    #[test]
    fn open_unknown_device_is_not_found() {
        let e = open_cm108("GIBT-ES-NICHT", 3).err().unwrap();
        let want = if cfg!(any(target_os = "linux", windows)) {
            io::ErrorKind::NotFound
        } else {
            io::ErrorKind::Unsupported
        };
        assert_eq!(e.kind(), want);
    }

    #[test]
    fn list_does_not_panic() {
        let _ = list_cm108_devices();
    }

    #[test]
    fn error_texts() {
        let t = |k| cm108_open_error(&io::Error::from(k), true);
        assert!(t(io::ErrorKind::NotFound).contains("nicht gefunden"));
        assert!(t(io::ErrorKind::PermissionDenied).contains("udev"));
        assert!(t(io::ErrorKind::Unsupported).contains("diesem System"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn parses_uevent() {
        let t = "DRIVER=hid-generic\nHID_ID=0003:00000D8C:00000012\n\
                 HID_NAME=C-Media Electronics Inc. USB PnP Sound Device\n\
                 HID_PHYS=usb-0000:00:14.0-3/input3\nHID_UNIQ=\n";
        let (v, p, name, phys) = sys::parse_uevent(t).unwrap();
        assert_eq!((v, p), (0x0d8c, 0x0012));
        assert_eq!(name, "C-Media Electronics Inc. USB PnP Sound Device");
        assert_eq!(phys, "usb-0000:00:14.0-3/input3");
        assert!(sys::parse_uevent("HID_NAME=x\n").is_none());
    }
}
