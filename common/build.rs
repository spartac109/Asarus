use ab_glyph::{Font, FontRef, ScaleFont, point};
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let font = FontRef::try_from_slice(epaint_default_fonts::UBUNTU_LIGHT).unwrap();
    let mut table = Vec::new();
    for size in [17., 21., 31.] {
        let scaled = font.as_scaled(size);
        for ch in (' '..='~').chain('А'..='я').chain("Ёё↑↓…·".chars()) {
            let mut glyph = scaled.scaled_glyph(ch);
            glyph.position = point(0., scaled.ascent());
            table.push(scaled.h_advance(glyph.id).round() as u8);
            if let Some(out) = font.outline_glyph(glyph) {
                let r = out.px_bounds();
                table.extend([
                    r.min.x as i8 as u8,
                    r.min.y as i8 as u8,
                    r.width() as u8,
                    r.height() as u8,
                ]);
                let i = table.len();
                table.resize(i + (r.width() * r.height()) as usize, 0);
                out.draw(|x, y, a| {
                    table[i + (x + y * r.width() as u32) as usize] = (a * 255.) as u8
                });
            } else {
                table.extend([0; 4]);
            }
        }
    }
    std::fs::write(
        std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("glyphs.bin"),
        table,
    )
    .unwrap();
}
