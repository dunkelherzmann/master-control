//! On Windows, gives the program its icon and file details, with the version core/build.rs worked out.

fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=assets/icon.ico");
        let version = std::env::var("DEP_MC_CORE_VERSION").expect("core/build.rs passes the version on");
        let mut parts = version.split('.').map(|part| part.parse::<u64>().unwrap_or(0));
        let packed = (0..4).fold(0u64, |sum, _| (sum << 16) | parts.next().unwrap_or(0).min(0xFFFF));
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("assets/icon.ico");
        resource.set("ProductName", "Master Control");
        resource.set("FileDescription", "Master Control");
        resource.set("CompanyName", "dunkelherzmann");
        resource.set("LegalCopyright", "Copyright (c) 2026 Herbert Cisneros");
        resource.set("ProductVersion", &version);
        resource.set("FileVersion", &version);
        resource.set_version_info(winresource::VersionInfo::FILEVERSION, packed);
        resource.set_version_info(winresource::VersionInfo::PRODUCTVERSION, packed);
        resource.compile().expect("the Windows resource compiler adds the icon and details");
    }
}
