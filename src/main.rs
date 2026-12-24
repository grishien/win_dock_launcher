#![cfg_attr(not(test), windows_subsystem = "windows")]

mod config;
mod shell;

use std::ffi::{c_void, OsString};
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use windows::core::{w, Ref, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, COLORREF, ERROR_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT,
    POINT, POINTL, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    AlphaBlend, BeginPaint, BitBlt, ClientToScreen, CreateCompatibleBitmap, CreateCompatibleDC,
    CreateFontW, CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, EndPaint, FillRect,
    InvalidateRect, SelectObject, SetBkMode, SetTextColor, AC_SRC_ALPHA, AC_SRC_OVER,
    BLENDFUNCTION, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH,
    DT_CENTER, DT_END_ELLIPSIS, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, FW_NORMAL, HBRUSH, HFONT,
    HGDIOBJ, OUT_DEFAULT_PRECIS, PAINTSTRUCT, SRCCOPY, TRANSPARENT,
};
use windows::Win32::System::Com::{
    CoInitializeEx, CoUninitialize, IDataObject, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{
    OleInitialize, OleUninitialize, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop, CF_HDROP,
    DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE, IDropTarget, IDropTarget_Impl,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    GetDpiForSystem, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_CONTROL, MOD_NOREPEAT, VK_ESCAPE, VK_F10,
};
use windows::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetMessageW, GetWindowLongPtrW, LoadCursorW, MessageBoxW, MoveWindow,
    PostMessageW, PostQuitMessage, RegisterClassW, SetForegroundWindow, SetWindowLongPtrW,
    ShowWindow, SystemParametersInfoW, TrackPopupMenu, TranslateMessage, CREATESTRUCTW, CS_HREDRAW,
    CS_VREDRAW, GWLP_USERDATA, HICON, IDC_ARROW, MB_ICONERROR, MB_OK, MF_STRING, MSG,
    SPI_GETWORKAREA, SW_HIDE, SW_SHOW, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, WM_DESTROY, WM_DROPFILES, WM_ERASEBKGND, WM_HOTKEY, WM_KEYDOWN,
    WM_LBUTTONUP, WM_NCCREATE, WM_NULL, WM_PAINT, WM_RBUTTONUP, WNDCLASSW, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};

const CLASS_NAME: PCWSTR = w!("SlideDockWindow");
const HOTKEY_ID: i32 = 1;
const MUTEX_NAME: PCWSTR = w!("Local\\slidedock_single_instance");
const MENU_DELETE: usize = 1;
const MENU_OPEN_FOLDER: usize = 2;
const MENU_EXIT: usize = 3;

struct Entry {
    item: config::Item,
    icon: Option<shell::Icon>,
}

struct AppState {
    hwnd: HWND,
    dpi: u32,
    width: i32,
    height: i32,
    visible: bool,
    hint_font: HFONT,
    label_font: HFONT,
    icon_px: i32,
    cols: i32,
    rows: i32,
    pad: i32,
    grid_x: i32,
    cell_w: i32,
    cell_h: i32,
    config_path: PathBuf,
    entries: Vec<Entry>,
}

impl AppState {
    fn new(dpi: u32, config_path: PathBuf, items: Vec<config::Item>) -> Self {
        let (hint_font, label_font) = unsafe { (create_font(14, dpi), create_font(12, dpi)) };
        let icon_px = scale_value(dpi, 48);
        let entries = items
            .into_iter()
            .map(|item| {
                let icon = shell::load_icon(&item.path, icon_px);
                Entry { item, icon }
            })
            .collect();
        Self {
            hwnd: HWND::default(),
            dpi,
            width: 0,
            height: 0,
            visible: false,
            hint_font,
            label_font,
            icon_px,
            cols: 1,
            rows: 1,
            pad: 0,
            grid_x: 0,
            cell_w: 0,
            cell_h: 0,
            config_path,
            entries,
        }
    }

    fn scale(&self, value: i32) -> i32 {
        scale_value(self.dpi, value)
    }

    fn layout(&mut self) -> (i32, i32, i32, i32) {
        let work = primary_work_area();
        let pad = self.scale(16);
        let cell_width = self.scale(72);
        let cell_height = self.scale(80);
        let min_width = self.scale(320);

        let work_width = work.right - work.left;
        let work_height = work.bottom - work.top;
        let max_cols = ((work_width - 2 * pad) / cell_width).max(1);

        let (columns, rows) = if self.entries.is_empty() {
            (1, 1)
        } else {
            let count = self.entries.len() as i32;
            let columns = count.min(max_cols);
            let rows = (count + columns - 1) / columns;
            (columns, rows)
        };
        let width = (columns * cell_width + 2 * pad).max(min_width);
        let height = rows * cell_height;

        self.cols = columns;
        self.rows = rows;
        self.pad = pad;
        self.grid_x = (width - columns * cell_width) / 2;
        self.cell_w = cell_width;
        self.cell_h = cell_height;

        let x = work.left + (work_width - width) / 2;
        let y = work.top + (work_height - height) / 2;
        self.width = width;
        self.height = height;
        (x, y, width, height)
    }

    unsafe fn relayout(&mut self) {
        let (x, y, width, height) = self.layout();
        let _ = MoveWindow(self.hwnd, x, y, width, height, true);
        let _ = InvalidateRect(Some(self.hwnd), None, true);
    }

    unsafe fn show(&mut self) {
        let _ = ShowWindow(self.hwnd, SW_SHOW);
        let _ = SetForegroundWindow(self.hwnd);
        self.visible = true;
        let _ = InvalidateRect(Some(self.hwnd), None, true);
    }

    unsafe fn hide(&mut self) {
        let _ = ShowWindow(self.hwnd, SW_HIDE);
        self.visible = false;
    }

    unsafe fn toggle(&mut self) {
        if self.visible {
            self.hide();
        } else {
            self.show();
        }
    }

    fn item_at(&self, x: i32, y: i32) -> Option<usize> {
        if self.entries.is_empty() || x < self.grid_x || y < 0 {
            return None;
        }
        let col = (x - self.grid_x) / self.cell_w;
        let row = y / self.cell_h;
        if col < 0 || row < 0 || col >= self.cols || row >= self.rows {
            return None;
        }
        let index = (row * self.cols + col) as usize;
        if index < self.entries.len() {
            Some(index)
        } else {
            None
        }
    }

    fn save_config(&self) {
        let items: Vec<config::Item> = self.entries.iter().map(|entry| entry.item.clone()).collect();
        if let Err(error) = config::save(&self.config_path, &items) {
            show_error(
                Some(self.hwnd),
                &format!("РќРµ СѓРґР°Р»РѕСЃСЊ СЃРѕС…СЂР°РЅРёС‚СЊ РєРѕРЅС„РёРі:\n{error}"),
            );
        }
    }

    unsafe fn on_drop(&mut self, wparam: WPARAM) {
        let hdrop = HDROP(wparam.0 as *mut c_void);
        let paths = hdrop_paths(hdrop);
        DragFinish(hdrop);
        self.add_paths(paths);
    }

    unsafe fn add_paths(&mut self, paths: Vec<String>) {
        if paths.is_empty() {
            return;
        }

        for path in paths {
            let icon = shell::load_icon(&path, self.icon_px);
            self.entries.push(Entry {
                item: config::Item {
                    path,
                    args: String::new(),
                },
                icon,
            });
        }
        self.save_config();
        self.relayout();
    }

    unsafe fn paint(&mut self) {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(self.hwnd, &mut ps);
        if hdc.is_invalid() {
            return;
        }

        let width = self.width;
        let height = self.height;
        let mem_dc = CreateCompatibleDC(Some(hdc));
        let bitmap = CreateCompatibleBitmap(hdc, width, height);
        let old_bitmap = SelectObject(mem_dc, HGDIOBJ(bitmap.0));

        let background = CreateSolidBrush(rgb(28, 30, 34));
        let rect = RECT {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        };
        FillRect(mem_dc, &rect, background);
        let _ = DeleteObject(HGDIOBJ(background.0));

        SetBkMode(mem_dc, TRANSPARENT);
        SetTextColor(mem_dc, rgb(214, 218, 224));

        if self.entries.is_empty() {
            SelectObject(mem_dc, HGDIOBJ(self.hint_font.0));
            let mut text: Vec<u16> = "РџРµСЂРµС‚Р°С‰РёС‚Рµ С„Р°Р№Р»".encode_utf16().collect();
            let mut text_rect = rect;
            DrawTextW(
                mem_dc,
                &mut text,
                &mut text_rect,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        } else {
            SelectObject(mem_dc, HGDIOBJ(self.label_font.0));
            let source_dc = CreateCompatibleDC(Some(mem_dc));
            for (index, entry) in self.entries.iter().enumerate() {
                let col = index as i32 % self.cols;
                let row = index as i32 / self.cols;
                let cell_x = self.grid_x + col * self.cell_w;
                let cell_y = row * self.cell_h;

                if let Some(icon) = &entry.icon {
                    let icon_x = cell_x + (self.cell_w - self.icon_px) / 2;
                    let icon_y = cell_y + self.scale(6);
                    let old_source = SelectObject(source_dc, HGDIOBJ(icon.bitmap.0));
                    if icon.alpha {
                        let blend = BLENDFUNCTION {
                            BlendOp: AC_SRC_OVER as u8,
                            BlendFlags: 0,
                            SourceConstantAlpha: 255,
                            AlphaFormat: AC_SRC_ALPHA as u8,
                        };
                        let _ = AlphaBlend(
                            mem_dc,
                            icon_x,
                            icon_y,
                            self.icon_px,
                            self.icon_px,
                            source_dc,
                            0,
                            0,
                            self.icon_px,
                            self.icon_px,
                            blend,
                        );
                    } else {
                        let _ = BitBlt(
                            mem_dc,
                            icon_x,
                            icon_y,
                            self.icon_px,
                            self.icon_px,
                            Some(source_dc),
                            0,
                            0,
                            SRCCOPY,
                        );
                    }
                    SelectObject(source_dc, old_source);
                }

                let mut label: Vec<u16> = file_name(&entry.item.path).encode_utf16().collect();
                if !label.is_empty() {
                    let margin = self.scale(2);
                    let mut text_rect = RECT {
                        left: cell_x + margin,
                        top: cell_y + self.scale(55),
                        right: cell_x + self.cell_w - margin,
                        bottom: cell_y + self.cell_h - margin,
                    };
                    DrawTextW(
                        mem_dc,
                        &mut label,
                        &mut text_rect,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                    );
                }
            }
            let _ = DeleteDC(source_dc);
        }

        let _ = BitBlt(hdc, 0, 0, width, height, Some(mem_dc), 0, 0, SRCCOPY);

        SelectObject(mem_dc, old_bitmap);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        let _ = DeleteDC(mem_dc);
        let _ = EndPaint(self.hwnd, &ps);
    }
}

impl Drop for AppState {
    fn drop(&mut self) {
        unsafe {
            if !self.hint_font.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(self.hint_font.0));
            }
            if !self.label_font.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(self.label_font.0));
            }
        }
    }
}

fn scale_value(dpi: u32, value: i32) -> i32 {
    (value as f64 * dpi as f64 / 96.0).round() as i32
}

unsafe fn create_font(size_px: i32, dpi: u32) -> HFONT {
    CreateFontW(
        -scale_value(dpi, size_px),
        0,
        0,
        0,
        FW_NORMAL.0 as i32,
        0,
        0,
        0,
        DEFAULT_CHARSET,
        OUT_DEFAULT_PRECIS,
        CLIP_DEFAULT_PRECIS,
        CLEARTYPE_QUALITY,
        DEFAULT_PITCH.0 as u32,
        w!("Segoe UI"),
    )
}

fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(r as u32 | ((g as u32) << 8) | ((b as u32) << 16))
}

fn file_name(path: &str) -> &str {
    Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(path)
}

fn to_wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn mouse_pos(lparam: LPARAM) -> (i32, i32) {
    let x = (lparam.0 & 0xFFFF) as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
    (x, y)
}

fn hdrop_format() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

unsafe fn hdrop_paths(hdrop: HDROP) -> Vec<String> {
    let count = DragQueryFileW(hdrop, u32::MAX, None);
    let mut paths = Vec::new();
    for index in 0..count {
        let length = DragQueryFileW(hdrop, index, None) as usize;
        if length == 0 {
            continue;
        }
        let mut buffer = vec![0u16; length + 1];
        let copied = DragQueryFileW(hdrop, index, Some(&mut buffer[..length + 1])) as usize;
        if copied == 0 {
            continue;
        }
        let path = OsString::from_wide(&buffer[..copied])
            .to_string_lossy()
            .into_owned();
        paths.push(path);
    }
    paths
}

#[windows::core::implement(IDropTarget)]
struct FileDropTarget {
    hwnd: isize,
}

impl IDropTarget_Impl for FileDropTarget_Impl {
    fn DragEnter(
        &self,
        pdataobj: Ref<'_, IDataObject>,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let format = hdrop_format();
        let accepted = match pdataobj.as_ref() {
            Some(data) => unsafe { data.QueryGetData(&format).0 >= 0 },
            None => false,
        };
        unsafe {
            *pdweffect = if accepted {
                DROPEFFECT_COPY
            } else {
                DROPEFFECT_NONE
            };
        }
        Ok(())
    }

    fn DragOver(
        &self,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        unsafe {
            *pdweffect = DROPEFFECT_COPY;
        }
        Ok(())
    }

    fn DragLeave(&self) -> windows::core::Result<()> {
        Ok(())
    }

    fn Drop(
        &self,
        pdataobj: Ref<'_, IDataObject>,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        unsafe {
            *pdweffect = DROPEFFECT_NONE;
            let data = match pdataobj.as_ref() {
                Some(data) => data,
                None => return Ok(()),
            };
            let format = hdrop_format();
            let mut medium = match data.GetData(&format) {
                Ok(medium) => medium,
                Err(_) => return Ok(()),
            };
            let hdrop = HDROP(medium.u.hGlobal.0);
            let paths = hdrop_paths(hdrop);
            ReleaseStgMedium(&mut medium);
            if paths.is_empty() {
                return Ok(());
            }
            *pdweffect = DROPEFFECT_COPY;
            let hwnd = HWND(self.hwnd as *mut c_void);
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
            if !ptr.is_null() {
                (*ptr).add_paths(paths);
            }
        }
        Ok(())
    }
}

fn primary_work_area() -> RECT {
    let mut rect = RECT::default();
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut rect as *mut RECT as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS::default(),
        );
    }
    rect
}

fn show_error(hwnd: Option<HWND>, text: &str) {
    let text = to_wide(text);
    let caption = to_wide("slidedock");
    unsafe {
        MessageBoxW(
            hwnd,
            PCWSTR(text.as_ptr()),
            PCWSTR(caption.as_ptr()),
            MB_OK | MB_ICONERROR,
        );
    }
}

unsafe fn show_icon_menu(
    ptr: *mut AppState,
    hwnd: HWND,
    index: usize,
    client_x: i32,
    client_y: i32,
) {
    let menu = match CreatePopupMenu() {
        Ok(menu) => menu,
        Err(_) => return,
    };
    let _ = AppendMenuW(menu, MF_STRING, MENU_DELETE, w!("РЈРґР°Р»РёС‚СЊ"));
    let _ = AppendMenuW(menu, MF_STRING, MENU_OPEN_FOLDER, w!("РћС‚РєСЂС‹С‚СЊ РїР°РїРєСѓ"));
    let _ = AppendMenuW(menu, MF_STRING, MENU_EXIT, w!("Р’С‹С…РѕРґ"));

    let mut point = POINT {
        x: client_x,
        y: client_y,
    };
    let _ = ClientToScreen(hwnd, &mut point);
    let _ = SetForegroundWindow(hwnd);
    let command = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_RIGHTBUTTON,
        point.x,
        point.y,
        None,
        hwnd,
        None,
    )
    .0 as usize;
    let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
    let _ = DestroyMenu(menu);

    match command {
        MENU_DELETE => {
            let state = &mut *ptr;
            if index < state.entries.len() {
                state.entries.remove(index);
                state.save_config();
                state.relayout();
            }
        }
        MENU_OPEN_FOLDER => {
            let item = {
                let state = &*ptr;
                state
                    .entries
                    .get(index)
                    .map(|entry| entry.item.clone())
            };
            if let Some(item) = item {
                shell::open_folder(hwnd, &item.path);
            }
        }
        MENU_EXIT => {
            let _ = DestroyWindow(hwnd);
        }
        _ => {}
    }
}

unsafe extern "system" fn wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        if msg == WM_NCCREATE {
            let create = lparam.0 as *const CREATESTRUCTW;
            if !create.is_null() {
                let ptr = (*create).lpCreateParams as *mut AppState;
                if !ptr.is_null() {
                    (*ptr).hwnd = hwnd;
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, ptr as isize);
                }
            }
        }

        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
        if !ptr.is_null() {
            match msg {
                WM_HOTKEY if wparam.0 as i32 == HOTKEY_ID => {
                    (*ptr).toggle();
                    return LRESULT(0);
                }
                WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 => {
                    (*ptr).hide();
                    return LRESULT(0);
                }
                WM_DROPFILES => {
                    (*ptr).on_drop(wparam);
                    return LRESULT(0);
                }
                WM_LBUTTONUP => {
                    let (x, y) = mouse_pos(lparam);
                    let item = {
                        let state = &*ptr;
                        state
                            .item_at(x, y)
                            .map(|index| state.entries[index].item.clone())
                    };
                    if let Some(item) = item {
                        shell::launch(hwnd, &item.path, &item.args);
                        (*ptr).hide();
                    }
                    return LRESULT(0);
                }
                WM_RBUTTONUP => {
                    let (x, y) = mouse_pos(lparam);
                    let index = {
                        let state = &*ptr;
                        state.item_at(x, y)
                    };
                    if let Some(index) = index {
                        show_icon_menu(ptr, hwnd, index, x, y);
                    }
                    return LRESULT(0);
                }
                WM_PAINT => {
                    (*ptr).paint();
                    return LRESULT(0);
                }
                WM_ERASEBKGND => return LRESULT(1),
                WM_DESTROY => {
                    let _ = RevokeDragDrop(hwnd);
                    let _ = UnregisterHotKey(Some(hwnd), HOTKEY_ID);
                    PostQuitMessage(0);
                    return LRESULT(0);
                }
                _ => {}
            }
        }

        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

fn main() {
    unsafe {
        if let Err(error) = run() {
            show_error(None, &error);
        }
    }
}

unsafe fn run() -> Result<(), String> {
    let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    let dpi = GetDpiForSystem().max(96);

    let mutex = CreateMutexW(None, true, MUTEX_NAME)
        .map_err(|e| format!("РќРµ СѓРґР°Р»РѕСЃСЊ СЃРѕР·РґР°С‚СЊ РјСЊСЋС‚РµРєСЃ: {e}"))?;
    if GetLastError() == ERROR_ALREADY_EXISTS {
        let _ = CloseHandle(mutex);
        return Ok(());
    }

    let config_path = config::config_path()?;
    let items = config::load(&config_path)?;

    let com_result = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    let com_initialized = com_result.0 >= 0;
    let ole_initialized = OleInitialize(None).is_ok();

    let instance = GetModuleHandleW(None).map_err(|e| format!("РќРµ СѓРґР°Р»РѕСЃСЊ РїРѕР»СѓС‡РёС‚СЊ HINSTANCE: {e}"))?;
    let hinstance = HINSTANCE(instance.0);

    let cursor = LoadCursorW(None, IDC_ARROW).map_err(|e| format!("РќРµ СѓРґР°Р»РѕСЃСЊ Р·Р°РіСЂСѓР·РёС‚СЊ РєСѓСЂСЃРѕСЂ: {e}"))?;
    let window_class = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wndproc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinstance,
        hIcon: HICON::default(),
        hCursor: cursor,
        hbrBackground: HBRUSH::default(),
        lpszMenuName: PCWSTR::null(),
        lpszClassName: CLASS_NAME,
    };
    if RegisterClassW(&window_class) == 0 {
        return Err(format!(
            "РќРµ СѓРґР°Р»РѕСЃСЊ Р·Р°СЂРµРіРёСЃС‚СЂРёСЂРѕРІР°С‚СЊ РєР»Р°СЃСЃ РѕРєРЅР°: {}",
            GetLastError().0
        ));
    }

    let mut state = Box::new(AppState::new(dpi, config_path, items));
    let (x, y, width, height) = state.layout();
    let state_ptr = &mut *state as *mut AppState as *const c_void;

    let hwnd = CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
        CLASS_NAME,
        w!("slidedock"),
        WS_POPUP,
        x,
        y,
        width,
        height,
        None,
        None,
        Some(hinstance),
        Some(state_ptr),
    )
    .map_err(|e| format!("РќРµ СѓРґР°Р»РѕСЃСЊ СЃРѕР·РґР°С‚СЊ РѕРєРЅРѕ: {e}"))?;

    DragAcceptFiles(hwnd, true);

    let drop_target: IDropTarget = FileDropTarget {
        hwnd: hwnd.0 as isize,
    }
    .into();
    let _ = RegisterDragDrop(hwnd, &drop_target);

    if let Err(error) = RegisterHotKey(
        Some(hwnd),
        HOTKEY_ID,
        MOD_CONTROL | MOD_NOREPEAT,
        VK_F10.0 as u32,
    ) {
        show_error(
            Some(hwnd),
            &format!("РќРµ СѓРґР°Р»РѕСЃСЊ Р·Р°СЂРµРіРёСЃС‚СЂРёСЂРѕРІР°С‚СЊ С…РѕС‚РєРµР№ Ctrl+F10: {error}"),
        );
        let _ = DestroyWindow(hwnd);
    } else {
        let mut message = MSG::default();
        loop {
            let result = GetMessageW(&mut message, None, 0, 0);
            if result.0 == 0 || result.0 == -1 {
                break;
            }
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }

    drop(state);
    drop(drop_target);
    if ole_initialized {
        OleUninitialize();
    }
    if com_initialized {
        CoUninitialize();
    }
    let _ = CloseHandle(mutex);
    Ok(())
}
