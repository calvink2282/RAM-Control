use std::{ffi::{CStr, CString}, os::raw::c_char};

pub struct AdCard {
    pub label: String,
    pub brand: String,
    pub text: String,
    pub body: String,
    pub cta: String,
    pub url: String,
    pub impression_url: String,
}

unsafe fn read_string(ptr: *mut c_char) -> String {
    if ptr.is_null() { return String::new(); }
    CStr::from_ptr(ptr).to_string_lossy().into_owned()
}

pub fn fetch(token: String) -> Option<AdCard> {
    let token = CString::new(token).ok()?;
    let client = CString::new("ram-control-windows").ok()?;
    let ad = adviverse_desktop_native::adviverse_fetch_ad(
        token.as_ptr(), std::ptr::null(), std::ptr::null(), std::ptr::null(),
        client.as_ptr(), std::ptr::null(), 2500,
    );
    if ad.is_null() { return None; }
    let result = unsafe {
        let a = &*ad;
        AdCard {
            label: read_string(a.label),
            brand: read_string(a.brand),
            text: read_string(a.text),
            body: read_string(a.body),
            cta: read_string(a.cta),
            url: read_string(a.url),
            impression_url: read_string(a.impression_url),
        }
    };
    adviverse_desktop_native::adviverse_free_ad(ad);
    if result.text.is_empty() { None } else { Some(result) }
}

pub fn impression(url: &str) {
    if let Ok(url) = CString::new(url) {
        adviverse_desktop_native::adviverse_fire_impression(url.as_ptr());
    }
}

pub fn click(url: &str) {
    if let Ok(url) = CString::new(url) {
        adviverse_desktop_native::adviverse_open_click(url.as_ptr());
    }
}
