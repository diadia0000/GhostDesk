//! GDI／GDI+ 的安全包裝：離屏畫布、圓角矩形、文字與圖片。

use std::marker::PhantomData;
use std::ptr;

use windows_sys::core::{w, PCWSTR};
use windows_sys::Win32::Foundation::{POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, ReleaseDC,
    SelectObject, HBITMAP, HDC, HGDIOBJ, SRCCOPY,
};
use windows_sys::Win32::Graphics::GdiPlus::*;
use windows_sys::Win32::System::LibraryLoader::{
    FindResourceW, LoadResource, LockResource, SizeofResource,
};
use windows_sys::Win32::UI::Shell::SHCreateMemStream;

use crate::util::{module_handle, resource, wide};

const RT_RCDATA: PCWSTR = 10 as PCWSTR;

/// GDI+ 執行環境；必須比所有 `Canvas` 與 `Image` 活得久。
pub struct GdiPlus(usize);

impl GdiPlus {
    pub fn start() -> Self {
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            ..Default::default()
        };
        let mut token = 0;
        unsafe { GdiplusStartup(&mut token, &input, ptr::null_mut()) };
        Self(token)
    }
}

impl Drop for GdiPlus {
    fn drop(&mut self) {
        if self.0 != 0 {
            unsafe { GdiplusShutdown(self.0) };
        }
    }
}

/// 與螢幕相容的離屏點陣圖。
pub struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    pub width: i32,
    pub height: i32,
}

impl Surface {
    pub fn new(width: i32, height: i32) -> Option<Self> {
        if width <= 0 || height <= 0 {
            return None;
        }
        unsafe {
            let screen = GetDC(ptr::null_mut());
            let bitmap = CreateCompatibleBitmap(screen, width, height);
            let dc = CreateCompatibleDC(screen);
            ReleaseDC(ptr::null_mut(), screen);
            if bitmap.is_null() || dc.is_null() {
                DeleteObject(bitmap);
                DeleteDC(dc);
                return None;
            }
            Some(Self {
                dc,
                bitmap,
                previous: SelectObject(dc, bitmap),
                width,
                height,
            })
        }
    }

    /// 擷取螢幕上的一塊區域。
    pub fn capture(area: &RECT) -> Option<Self> {
        let surface = Self::new(area.right - area.left, area.bottom - area.top)?;
        unsafe {
            let screen = GetDC(ptr::null_mut());
            surface.copy_from(screen, area.left, area.top);
            ReleaseDC(ptr::null_mut(), screen);
        }
        Some(surface)
    }

    pub fn dc(&self) -> HDC {
        self.dc
    }

    /// 以 `(x, y)` 為左上角，從 `source` 複製與本畫布同大的區域。
    pub fn copy_from(&self, source: HDC, x: i32, y: i32) {
        unsafe {
            BitBlt(
                self.dc,
                0,
                0,
                self.width,
                self.height,
                source,
                x,
                y,
                SRCCOPY,
            )
        };
    }

    pub fn copy_to(&self, target: HDC) {
        unsafe {
            BitBlt(
                target,
                0,
                0,
                self.width,
                self.height,
                self.dc,
                0,
                0,
                SRCCOPY,
            )
        };
    }

    /// `scale` 是每個邏輯像素對應的實體像素數；畫布座標一律用邏輯像素。
    pub fn canvas(&self, scale: f32) -> Canvas<'_> {
        let mut graphics = ptr::null_mut();
        unsafe {
            GdipCreateFromHDC(self.dc, &mut graphics);
            GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
            GdipSetPixelOffsetMode(graphics, PixelOffsetModeHalf);
            GdipSetTextRenderingHint(graphics, TextRenderingHintAntiAlias);
            GdipSetInterpolationMode(graphics, InterpolationModeHighQualityBicubic);
        }
        Canvas {
            graphics,
            scale,
            surface: PhantomData,
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.previous);
            DeleteDC(self.dc);
            DeleteObject(self.bitmap);
        }
    }
}

/// 邏輯像素座標的矩形。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Area {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn inset(self, amount: f32) -> Self {
        Self::new(
            self.x + amount,
            self.y + amount,
            self.width - amount * 2.0,
            self.height - amount * 2.0,
        )
    }

    /// 換算成實體像素。
    pub fn to_pixels(self, scale: f32) -> RECT {
        let px = |value: f32| (value * scale).round() as i32;
        RECT {
            left: px(self.x),
            top: px(self.y),
            right: px(self.x + self.width),
            bottom: px(self.y + self.height),
        }
    }
}

#[derive(Clone, Copy)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy)]
pub struct TextStyle {
    pub size: f32,
    pub semibold: bool,
    pub color: u32,
    pub align: Align,
}

/// 顏色一律為 0xAARRGGBB。
pub struct Canvas<'a> {
    graphics: *mut GpGraphics,
    scale: f32,
    surface: PhantomData<&'a Surface>,
}

impl Canvas<'_> {
    pub fn fill(&self, area: Area, radius: f32, color: u32) {
        self.with_path(area, radius, |path| unsafe {
            let mut brush = ptr::null_mut();
            GdipCreateSolidFill(color, &mut brush);
            GdipFillPath(self.graphics, brush.cast(), path);
            GdipDeleteBrush(brush.cast());
        });
    }

    /// 線條畫在 `area` 內側，不會被裁掉。
    pub fn stroke(&self, area: Area, radius: f32, width: f32, color: u32) {
        self.with_path(area.inset(width / 2.0), radius, |path| unsafe {
            let mut pen = ptr::null_mut();
            GdipCreatePen1(color, width * self.scale, UnitPixel, &mut pen);
            GdipDrawPath(self.graphics, pen, path);
            GdipDeletePen(pen);
        });
    }

    fn with_path(&self, area: Area, radius: f32, draw: impl FnOnce(*mut GpPath)) {
        let s = self.scale;
        let (x, y) = (area.x * s, area.y * s);
        let (width, height) = (area.width * s, area.height * s);
        // 直徑為零的弧會讓 GDI+ 失敗，所以直角用極小的圓角代替。
        let diameter = (radius * 2.0 * s).clamp(0.01, width.min(height).max(0.01));
        let (right, bottom) = (x + width - diameter, y + height - diameter);
        unsafe {
            let mut path = ptr::null_mut();
            GdipCreatePath(FillModeAlternate, &mut path);
            GdipAddPathArc(path, x, y, diameter, diameter, 180.0, 90.0);
            GdipAddPathArc(path, right, y, diameter, diameter, 270.0, 90.0);
            GdipAddPathArc(path, right, bottom, diameter, diameter, 0.0, 90.0);
            GdipAddPathArc(path, x, bottom, diameter, diameter, 90.0, 90.0);
            GdipClosePathFigure(path);
            draw(path);
            GdipDeletePath(path);
        }
    }

    /// 單行文字，垂直置中，過長時以刪節號結尾。
    pub fn text(&self, text: &str, area: Area, style: TextStyle) {
        let text = wide(text);
        let s = self.scale;
        let layout = RectF {
            X: area.x * s,
            Y: area.y * s,
            Width: area.width * s,
            Height: area.height * s,
        };
        let align = match style.align {
            Align::Left => StringAlignmentNear,
            Align::Center => StringAlignmentCenter,
            Align::Right => StringAlignmentFar,
        };
        unsafe {
            let family = font_family(style.semibold);
            let (mut font, mut format, mut brush) =
                (ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
            GdipCreateFont(
                family,
                style.size * s,
                FontStyleRegular,
                UnitPixel,
                &mut font,
            );
            GdipCreateStringFormat(StringFormatFlagsNoWrap, 0, &mut format);
            GdipSetStringFormatAlign(format, align);
            GdipSetStringFormatLineAlign(format, StringAlignmentCenter);
            GdipSetStringFormatTrimming(format, StringTrimmingEllipsisCharacter);
            GdipCreateSolidFill(style.color, &mut brush);
            GdipDrawString(
                self.graphics,
                text.as_ptr(),
                -1,
                font,
                &layout,
                format,
                brush.cast_const().cast(),
            );
            GdipDeleteBrush(brush.cast());
            GdipDeleteStringFormat(format);
            GdipDeleteFont(font);
            GdipDeleteFontFamily(family);
        }
    }

    /// 等比例放大到填滿 `area`，超出的部分平均裁掉。
    pub fn image_cover(&self, image: &Image, area: Area) {
        let source = cover_crop(image.width, image.height, area.width, area.height);
        let s = self.scale;
        unsafe {
            GdipDrawImageRectRect(
                self.graphics,
                image.handle,
                area.x * s,
                area.y * s,
                area.width * s,
                area.height * s,
                source.x,
                source.y,
                source.width,
                source.height,
                UnitPixel,
                ptr::null(),
                0,
                ptr::null_mut(),
            );
        }
    }
}

impl Drop for Canvas<'_> {
    fn drop(&mut self) {
        unsafe { GdipDeleteGraphics(self.graphics) };
    }
}

unsafe fn font_family(semibold: bool) -> *mut GpFontFamily {
    let names: [PCWSTR; 2] = if semibold {
        [w!("Segoe UI Semibold"), w!("Segoe UI")]
    } else {
        [w!("Segoe UI Variable Text"), w!("Segoe UI")]
    };
    let mut family = ptr::null_mut();
    for name in names {
        if GdipCreateFontFamilyFromName(name, ptr::null_mut(), &mut family) == Ok {
            return family;
        }
    }
    GdipGetGenericFontFamilySansSerif(&mut family);
    family
}

/// 在來源圖中取出與目標相同比例、置中的最大區域。
fn cover_crop(image_width: f32, image_height: f32, width: f32, height: f32) -> Area {
    let scale = (width / image_width).max(height / image_height);
    let (crop_width, crop_height) = (width / scale, height / scale);
    Area::new(
        (image_width - crop_width) / 2.0,
        (image_height - crop_height) / 2.0,
        crop_width,
        crop_height,
    )
}

/// GDI+ 支援的圖片（BMP、JPEG、PNG、GIF）。
pub struct Image {
    handle: *mut GpImage,
    /// 圖片資料的來源串流；GDI+ 要求它活得比圖片久。
    stream: *mut core::ffi::c_void,
    width: f32,
    height: f32,
}

impl Image {
    /// 圖片存在期間檔案會被鎖住，用完應盡快釋放。
    pub fn from_file(path: &str) -> Option<Self> {
        let path = wide(path);
        let mut handle = ptr::null_mut();
        unsafe { GdipLoadImageFromFile(path.as_ptr(), &mut handle) };
        Self::new(handle, ptr::null_mut())
    }

    /// 讀取內嵌在執行檔裡的 RCDATA 資源。
    pub fn from_resource(id: u16) -> Option<Self> {
        unsafe {
            let module = module_handle();
            let info = FindResourceW(module, resource(id), RT_RCDATA);
            if info.is_null() {
                return None;
            }
            let data = LockResource(LoadResource(module, info));
            let stream = SHCreateMemStream(data.cast(), SizeofResource(module, info));
            if stream.is_null() {
                return None;
            }
            let mut handle = ptr::null_mut();
            GdipLoadImageFromStream(stream, &mut handle);
            Self::new(handle, stream)
        }
    }

    fn new(handle: *mut GpImage, stream: *mut core::ffi::c_void) -> Option<Self> {
        // 先建立 Self，讀取失敗時由 Drop 釋放資源。
        let mut image = Self {
            handle,
            stream,
            width: 0.0,
            height: 0.0,
        };
        if handle.is_null() {
            return None;
        }
        let (mut width, mut height) = (0, 0);
        unsafe {
            GdipGetImageWidth(handle, &mut width);
            GdipGetImageHeight(handle, &mut height);
        }
        (image.width, image.height) = (width as f32, height as f32);
        (width > 0 && height > 0).then_some(image)
    }
}

impl Drop for Image {
    fn drop(&mut self) {
        unsafe {
            if !self.handle.is_null() {
                GdipDisposeImage(self.handle);
            }
            if !self.stream.is_null() {
                // windows-sys 不提供 COM 方法；IUnknown::Release 固定是虛擬表的第三項。
                type Release = unsafe extern "system" fn(*mut core::ffi::c_void) -> u32;
                let vtable = *self.stream.cast::<*const Release>();
                (*vtable.add(2))(self.stream);
            }
        }
    }
}

/// 判斷點是否在矩形內（右、下邊界不含）。
pub fn contains(rect: &RECT, point: POINT) -> bool {
    (rect.left..rect.right).contains(&point.x) && (rect.top..rect.bottom).contains(&point.y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_crops_the_longer_side_evenly() {
        assert_eq!(
            cover_crop(200.0, 100.0, 50.0, 50.0),
            Area::new(50.0, 0.0, 100.0, 100.0)
        );
        assert_eq!(
            cover_crop(100.0, 200.0, 50.0, 50.0),
            Area::new(0.0, 50.0, 100.0, 100.0)
        );
        assert_eq!(
            cover_crop(160.0, 90.0, 320.0, 180.0),
            Area::new(0.0, 0.0, 160.0, 90.0)
        );
    }

    #[test]
    fn pixel_edges_of_adjacent_areas_meet() {
        let top = Area::new(0.0, 0.0, 10.0, 33.0).to_pixels(1.25);
        let below = Area::new(0.0, 33.0, 10.0, 33.0).to_pixels(1.25);
        assert_eq!(top.bottom, below.top);
    }
}
