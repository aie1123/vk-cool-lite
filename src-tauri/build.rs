// Gallery entries reference static slices. Browsing thumbnails doesn't
// decode or copy the full-resolution animations.
fn theme_catalog() {
    use std::{env, fs, path::PathBuf};
    let dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("resources/themes");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut entries = String::from("&[\n");
    let digits = format!("include_bytes!({:?})", dir.join("digits.bin"));
    let mut labels = String::from("[");
    let mut label_count = 0;
    for face in ["dial02", "dial10", "dial13"] {
        let path = dir.join(format!("{face}.ttf"));
        if path.is_file() {
            label_count += 1;
            labels.push_str(&format!(
                "({face:?},include_bytes!({path:?}),std::sync::OnceLock::new()),"
            ));
        }
    }
    for (prefix, range) in [("A005", 1..=32), ("VK03", 29..=31)] {
        for n in range {
            let id = format!("{prefix}-{n:02}");
            let file = |ext: &str| dir.join(format!("{id}.{ext}"));
            let name = fs::read_to_string(file("txt")).expect("theme title");
            let name = name.trim();
            let masks = file("fans");
            let fans = if masks.is_file() {
                let side = if prefix == "A005" { 40 } else { 32 };
                assert_eq!(
                    fs::metadata(&masks).unwrap().len(),
                    48 * side * side,
                    "{id} fan masks"
                );
                format!("include_bytes!({masks:?})")
            } else {
                "&[]".to_owned()
            };
            let gif = if file("gif").is_file() {
                format!("Some(include_bytes!({:?}))", file("gif"))
            } else {
                "None".to_owned()
            };
            entries.push_str(&format!(
                    "Theme{{id:{id:?},name:{:?},square:{},json:include_bytes!({:?}),thumbnail:include_bytes!({:?}),png:include_bytes!({:?}),overlay:include_bytes!({:?}),fans:{fans},gif:{gif}}},\n",
                    name, prefix=="A005",file("json"),file("jpg"),file("png"),file("overlay.png")
                ));
        }
    }
    entries.push(']');
    labels.push(']');
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("themes.rs"), entries).unwrap();
    fs::write(out.join("digits.rs"), digits).unwrap();
    fs::write(
        out.join("label_faces.rs"),
        format!("static LABELS: [LabelFace;{label_count}]={labels};"),
    )
    .unwrap();
}

fn main() {
    theme_catalog();
    let windows = tauri_build::WindowsAttributes::new()
        .app_manifest(include_str!("windows-app-manifest.xml"));
    tauri_build::try_build(tauri_build::Attributes::new().windows_attributes(windows))
        .expect("failed to build VK-Cool Lite");
}
