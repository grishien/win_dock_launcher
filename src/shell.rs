use std::ffi::c_void;
use std::mem::size_of;
use std::path::Path;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, SIZE};
use windows::Win32::Graphics::Gdi::{DeleteObject, GetObjectW, BITMAP, HBITMAP, HGDIOBJ};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, ShellExecuteW, SIIGBF_ICONONLY,
    SIIGBF_RESIZETOFIT,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::{show_error, to_wide};

pub struct Icon {
    pub bitmap: HBITMAP,
    pub alpha: bool,
}

impl Drop for Icon {
    fn drop(&mut self) {
        unsafe {
            if !self.bitmap.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
            }
        }
    }
}

pub fn load_icon(path: &str, size: i32) -> Option<Icon> {
    let wide = to_wide(path);
    let factory: IShellItemImageFactory =
        unsafe { SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None) }.ok()?;
    let bitmap = unsafe {
        factory.GetImage(
            SIZE { cx: size, cy: size },
            SIIGBF_ICONONLY | SIIGBF_RESIZETOFIT,
        )
    }
    .ok()?;
    if bitmap.is_invalid() {
        return None;
    }

    let mut info = BITMAP::default();
    let got = unsafe {
        GetObjectW(
            HGDIOBJ(bitmap.0),
            size_of::<BITMAP>() as i32,
            Some(&mut info as *mut BITMAP as *mut c_void),
        )
    };
    let alpha = got != 0 && info.bmBitsPixel == 32;
    Some(Icon { bitmap, alpha })
}

pub fn launch(hwnd: HWND, path: &str, args: &str) {
    let path_obj = Path::new(path);
    let directory = path_obj
        .parent()
        .map(|parent| parent.to_string_lossy().into_owned())
        .unwrap_or_default();
    let is_ps1 = path_obj
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.eq_ignore_ascii_case("ps1"))
        .unwrap_or(false);

    let (file, parameters) = if is_ps1 {
        let mut params = format!("-NoProfile -ExecutionPolicy Bypass -File \"{path}\"");
        if !args.trim().is_empty() {
            params.push(' ');
            params.push_str(args);
        }
        ("powershell.exe".to_string(), params)
    } else {
        (path.to_string(), args.to_string())
    };

    let wide_file = to_wide(&file);
    let wide_params = to_wide(&parameters);
    let wide_dir = to_wide(&directory);
    let dir_ptr = if directory.is_empty() {
        PCWSTR::null()
    } else {
        PCWSTR(wide_dir.as_ptr())
    };

    let result = unsafe {
        ShellExecuteW(
            Some(hwnd),
            w!("open"),
            PCWSTR(wide_file.as_ptr()),
            PCWSTR(wide_params.as_ptr()),
            dir_ptr,
            SW_SHOWNORMAL,
        )
    };
    let code = result.0 as isize;
    if code <= 32 {
        show_error(
            Some(hwnd),
            &format!("Не удалось запустить:\n{path}\nКод ошибки: {code}"),
        );
    }
}

pub fn open_folder(hwnd: HWND, path: &str) {
    let exe = to_wide("explorer.exe");
    let params = to_wide(&format!("/select,\"{path}\""));
    let result = unsafe {
        ShellExecuteW(
            Some(hwnd),
            w!("open"),
            PCWSTR(exe.as_ptr()),
            PCWSTR(params.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    let code = result.0 as isize;
    if code <= 32 {
        show_error(
            Some(hwnd),
            &format!("Не удалось открыть папку:\n{path}\nКод ошибки: {code}"),
        );
    }
}
