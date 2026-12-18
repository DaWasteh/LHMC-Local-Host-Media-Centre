fn main() {
    #[cfg(target_os = "windows")]
    windows_build();
}

#[cfg(target_os = "windows")]
fn windows_build() {
    use std::path::PathBuf;

    let logo_path = PathBuf::from("../../apps/lhmc_web/public/logo-mark.png");
    println!("cargo:rerun-if-changed={}", logo_path.display());

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let ico_path = out_dir.join("lhmc-server.ico");

    let img = image::open(&logo_path).expect("failed to load logo-mark.png for .ico generation");
    let mut icon_dir = ico::IconDir::new(ico::ResourceType::Icon);
    for size in [16u32, 24, 32, 48, 64, 128, 256] {
        let resized = img
            .resize_exact(size, size, image::imageops::FilterType::Lanczos3)
            .into_rgba8();
        let icon_image = ico::IconImage::from_rgba_data(size, size, resized.into_raw());
        let entry = ico::IconDirEntry::encode(&icon_image).expect("encode ico entry");
        icon_dir.add_entry(entry);
    }
    let ico_file = std::fs::File::create(&ico_path).expect("create lhmc-server.ico");
    icon_dir.write(ico_file).expect("write lhmc-server.ico");

    let mut res = winresource::WindowsResource::new();
    res.set_icon(ico_path.to_str().expect("utf8 ico path"));
    res.set("ProductName", "LHMC Server");
    res.set("FileDescription", "LHMC – Local Host Media Centre Server");
    res.set("OriginalFilename", "lhmc-server.exe");
    res.compile().expect("compile Windows resource");
}
