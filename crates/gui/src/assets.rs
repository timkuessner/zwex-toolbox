#[derive(Clone, Copy)]
pub struct Icon {
    pub uri: &'static str,
    pub bytes: &'static [u8],
}

macro_rules! icon {
    ($name:literal) => {
        Icon {
            uri: concat!("bytes://", $name, ".svg"),
            bytes: include_bytes!(concat!("assets/", $name, ".svg")),
        }
    };
}

pub const CHECK: Icon = icon!("check");
pub const LOGO: Icon = icon!("logo");
pub const PAUSE: Icon = icon!("pause");
pub const PLAY: Icon = icon!("play");
pub const SEARCH: Icon = icon!("search");
pub const SETTINGS: Icon = icon!("settings");
pub const UPDATE: Icon = icon!("update");
pub const CLOSE: Icon = icon!("close");
