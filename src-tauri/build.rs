fn main() {
    // One app command only; the capability grants it to the bundled pages (never to the site).
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(&["save_device_email"])),
    )
    .expect("tauri build script failed");
}
