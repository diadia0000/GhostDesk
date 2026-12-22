//! 控制面板背景圖：使用者自訂的點陣圖，或內嵌的預設圖。

use std::cell::{Cell, RefCell};
use std::mem;
use std::ptr;

use windows_sys::core::PCWSTR;
use windows_sys::Win32::Foundation::{HINSTANCE, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateSolidBrush, DeleteDC, DeleteObject, FillRect, GetObjectW,
    SelectObject, SetBrushOrgEx, SetStretchBltMode, StretchBlt, BITMAP, HALFTONE, HBITMAP, HDC,
    SRCCOPY,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    LoadImageW, IMAGE_BITMAP, IMAGE_FLAGS, LR_DEFAULTCOLOR, LR_LOADFROMFILE,
};

use crate::util::{module_handle, resource, BACKGROUND_RESOURCE};

/// RGB(45, 45, 48)，COLORREF 的位元組順序為 0x00BBGGRR。
const FILL_COLOR: u32 = 0x0030_2D2D;

struct Bitmap(HBITMAP);

impl Bitmap {
    fn load(instance: HINSTANCE, name: PCWSTR, flags: IMAGE_FLAGS) -> Option<Self> {
        let handle = unsafe { LoadImageW(instance, name, IMAGE_BITMAP, 0, 0, flags) };
        (!handle.is_null()).then_some(Self(handle))
    }
}

impl Drop for Bitmap {
    fn drop(&mut self) {
        unsafe { DeleteObject(self.0) };
    }
}

/// 點陣圖直到第一次繪製才載入，只在背景執行時不占記憶體。
#[derive(Default)]
pub struct Background {
    custom_path: RefCell<Option<Vec<u16>>>,
    bitmap: RefCell<Option<Bitmap>>,
    loaded: Cell<bool>,
}

impl Background {
    /// `path` 是以 NUL 結尾的 UTF-16 路徑；下次繪製時生效。
    pub fn set_custom(&self, path: Vec<u16>) {
        debug_assert_eq!(path.last(), Some(&0));
        self.custom_path.replace(Some(path));
        self.loaded.set(false);
    }

    pub fn paint(&self, hdc: HDC, area: &RECT) {
        unsafe {
            let brush = CreateSolidBrush(FILL_COLOR);
            FillRect(hdc, area, brush);
            DeleteObject(brush);
        }

        if !self.loaded.replace(true) {
            self.bitmap.replace(None); // 先釋放舊圖，避免同時占用兩份記憶體
            self.bitmap.replace(self.load());
        }
        if let Some(bitmap) = &*self.bitmap.borrow() {
            stretch(hdc, area, bitmap);
        }
    }

    /// 自訂圖讀取失敗時退回內嵌的預設圖。
    fn load(&self) -> Option<Bitmap> {
        let custom = self.custom_path.borrow();
        custom
            .as_ref()
            .and_then(|path| Bitmap::load(ptr::null_mut(), path.as_ptr(), LR_LOADFROMFILE))
            .or_else(|| {
                Bitmap::load(
                    module_handle(),
                    resource(BACKGROUND_RESOURCE),
                    LR_DEFAULTCOLOR,
                )
            })
    }
}

fn stretch(hdc: HDC, area: &RECT, bitmap: &Bitmap) {
    unsafe {
        let mut info = BITMAP::default();
        GetObjectW(
            bitmap.0,
            mem::size_of::<BITMAP>() as i32,
            ptr::from_mut(&mut info).cast(),
        );

        let source = CreateCompatibleDC(hdc);
        let previous = SelectObject(source, bitmap.0);
        SetStretchBltMode(hdc, HALFTONE);
        SetBrushOrgEx(hdc, 0, 0, ptr::null_mut()); // HALFTONE 模式要求重設筆刷原點
        StretchBlt(
            hdc,
            0,
            0,
            area.right,
            area.bottom,
            source,
            0,
            0,
            info.bmWidth,
            info.bmHeight,
            SRCCOPY,
        );
        SelectObject(source, previous);
        DeleteDC(source);
    }
}
