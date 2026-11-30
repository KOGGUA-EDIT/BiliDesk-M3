fn main() {
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../bilidesk-app/assets/icon.ico");
        res.set("ProductName", "BiliDesk-M3 Installer");
        res.set("FileDescription", "BiliDesk-M3 Material Design 3 Expressive Setup");
        let _ = res.compile();
    }
}
