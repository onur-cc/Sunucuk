/// Turns src/assets/logos/*.svg into 96x96 premultiplied RGBA, so the program needs no SVG code at run time.
fn logos() {
    println!("cargo:rerun-if-changed=src/assets/logos");
    use resvg::{tiny_skia, usvg};
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let mut files: Vec<_> = std::fs::read_dir("src/assets/logos").unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "svg")).collect();
    files.sort();
    let mut list = String::from("pub const LOGOS: &[(&str, &[u8])] = &[\n");
    for f in files {
        let name = f.file_stem().unwrap().to_str().unwrap();
        let tree = usvg::Tree::from_data(&std::fs::read(&f).unwrap(), &usvg::Options::default(), &usvg::Resolvers::default()).unwrap_or_else(|e| panic!("{name}: {e}"));
        // Fit what is actually drawn, not the canvas: the sources pad their artwork differently.
        let b = tree.root().abs_layer_bounding_box().unwrap_or_else(|| panic!("{name}: empty"));
        let k = 92.0 / b.width().max(b.height());
        let t = tiny_skia::Transform::from_translate(-b.x() - b.width() / 2.0, -b.y() - b.height() / 2.0).post_scale(k, k).post_translate(48.0, 48.0);
        let mut px = tiny_skia::Pixmap::new(96, 96).unwrap();
        resvg::render(&tree, t, &mut px.as_mut());
        std::fs::write(out.join(format!("{name}.rgba")), px.data()).unwrap();
        list += &format!("    ({name:?}, include_bytes!(concat!(env!(\"OUT_DIR\"), \"/{name}.rgba\"))),\n");
    }
    std::fs::write(out.join("logos.rs"), list + "];\n").unwrap();
}

/// Our own logo from PNG to RGBA at the sizes the program shows. Pictures drawn by egui are premultiplied, icons for Windows are not.
fn brand() {
    println!("cargo:rerun-if-changed=src/assets/brand");
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let open = |n: &str| image::open(format!("src/assets/brand/{n}.png")).unwrap_or_else(|e| panic!("{n}: {e}")).to_rgba8();
    let mut code = String::new();
    let save = |n: &str, i: &image::RgbaImage| {
        std::fs::write(out.join(format!("{n}.brand")), i.as_raw()).unwrap();
        format!("({}, {}, include_bytes!(concat!(env!(\"OUT_DIR\"), \"/{n}.brand\")))", i.width(), i.height())
    };
    for (n, height) in [("title-dark", 128), ("title-light", 128), ("mascot", 128)] {
        let mut i = open(n);
        // The mascot is shown in square places.
        if n == "mascot" {
            let side = i.width().max(i.height());
            let mut square = image::RgbaImage::new(side, side);
            image::imageops::overlay(&mut square, &i, (side - i.width()) as i64 / 2, (side - i.height()) as i64 / 2);
            i = square;
        }
        // Before scaling, so that the colour of invisible pixels cannot bleed into the edges.
        for p in i.pixels_mut() { let a = p.0[3] as u32; for c in &mut p.0[..3] { *c = (*c as u32 * a / 255) as u8; } }
        let width = (i.width() * height).div_ceil(i.height());
        let mut i = image::imageops::resize(&i, width, height, image::imageops::FilterType::Lanczos3);
        for p in i.pixels_mut() { let a = p.0[3]; for c in &mut p.0[..3] { *c = (*c).min(a); } }
        code += &format!("pub const {}: Picture = {};\n", n.replace('-', "_").to_uppercase(), save(n, &i));
    }
    let icon = image::imageops::resize(&open("icon"), 128, 128, image::imageops::FilterType::Lanczos3);
    code += &format!("pub const ICON: Picture = {};\n", save("icon", &icon));
    let tray: Vec<String> = [16, 20, 24, 32, 48].iter().map(|n| save(&format!("tray-{n}"), &open(&format!("tray-{n}")))).collect();
    code += &format!("const TRAY: [Picture; {}] = [{}];\n", tray.len(), tray.join(", "));
    std::fs::write(out.join("brand.rs"), code).unwrap();
}

fn main() {
    logos();
    brand();
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    winresource::WindowsResource::new()
        .set_icon("src/assets/brand/sunucuk.ico")
        .set("ProductName", "Sunucuk")
        .set("FileDescription", "Sunucuk - local web development environment")
        .compile()
        .unwrap();
}
