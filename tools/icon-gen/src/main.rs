//! Echo 资源工具（开发期使用，不进发布包）。
//!
//! 在仓库根目录运行：
//!   cargo run --release --manifest-path tools/icon-gen/Cargo.toml -- icons
//!       渲染 design/icons/*.svg → assets/app.ico、assets/tray/*.ico、design/icons/preview/*.png
//!   ... -- illus <src.png> <输出目录> [名字]
//!       清理杂点、裁掉透明边，导出 <名字>.png（高 120）与 <名字>@2x.png（高 240）
//!   ... -- cutout <in.png> <out.png> [容差]
//!       把从画布边缘连通的纸白 / 近白背景泛洪抠成透明
//!   ... -- alpha <png...>
//!       打印 alpha 通道统计，检查是否真透明
//!   ... -- wizard [大图源] [小图源]
//!       导出 Inno Setup 向导图：installer/wizard-image{,@2x}.bmp（164×314 / 328×628）
//!       和 installer/wizard-small{,@2x}.bmp（55×55 / 110×110），纸白底 #FAF6EF，24 位 BMP；
//!       预览 PNG 写到 installer/preview/（不进安装包）。默认源是 design/illustrations-src/bobo-wave.png / bobo-idle.png

use image::{imageops, Rgba, RgbaImage};
use std::path::{Path, PathBuf};
use std::{env, fs};

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let r = match args.first().map(String::as_str) {
        Some("icons") => icons(),
        Some("illus") if args.len() >= 3 => illus(&args[1], &args[2], args.get(3).map(String::as_str)),
        Some("cutout") if args.len() >= 3 => {
            cutout(&args[1], &args[2], args.get(3).and_then(|s| s.parse().ok()).unwrap_or(28))
        }
        Some("wizard") => wizard(
            args.get(1).map(String::as_str).unwrap_or("design/illustrations-src/bobo-wave.png"),
            args.get(2).map(String::as_str).unwrap_or("design/illustrations-src/bobo-idle.png"),
        ),
        Some("alpha") => {
            for p in &args[1..] {
                alpha_stats(p);
            }
            Ok(())
        }
        _ => Err("用法: icon-gen icons | illus <src> <dir> [name] | cutout <in> <out> [tol] | alpha <png...> | wizard [big] [small]".into()),
    };
    if let Err(e) = r {
        eprintln!("错误: {e}");
        std::process::exit(1);
    }
}

type R<T> = Result<T, String>;

// ---------------------------------------------------------------- SVG 渲染

fn render_svg(path: &Path, size: u32) -> R<RgbaImage> {
    let data = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let tree = resvg::usvg::Tree::from_data(&data, &resvg::usvg::Options::default())
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let mut pm = resvg::tiny_skia::Pixmap::new(size, size).unwrap();
    let ts = tree.size();
    let s = size as f32 / ts.width().max(ts.height());
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(s, s), &mut pm.as_mut());
    // tiny-skia 是预乘 alpha，转回直通 alpha
    let mut img = RgbaImage::new(size, size);
    for (i, c) in pm.pixels().iter().enumerate() {
        let c = c.demultiply();
        img.put_pixel(i as u32 % size, i as u32 / size, Rgba([c.red(), c.green(), c.blue(), c.alpha()]));
    }
    Ok(img)
}

// ---------------------------------------------------------------- ICO 打包

/// 小于 256 的尺寸写成 32 位 BMP（兼容性最好），256 写成 PNG。
fn write_ico(out: &Path, images: &[RgbaImage]) -> R<()> {
    let mut blobs = Vec::new();
    for img in images {
        let (w, h) = img.dimensions();
        if w >= 256 {
            let mut buf = Vec::new();
            img.write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)
                .map_err(|e| e.to_string())?;
            blobs.push(buf);
        } else {
            let mask_row = ((w + 31) / 32 * 4) as usize;
            let mut b = Vec::new();
            b.extend_from_slice(&40u32.to_le_bytes());
            b.extend_from_slice(&(w as i32).to_le_bytes());
            b.extend_from_slice(&((h * 2) as i32).to_le_bytes());
            b.extend_from_slice(&1u16.to_le_bytes());
            b.extend_from_slice(&32u16.to_le_bytes());
            b.extend_from_slice(&[0u8; 24]);
            for y in (0..h).rev() {
                for x in 0..w {
                    let p = img.get_pixel(x, y).0;
                    b.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
                }
            }
            for y in (0..h).rev() {
                let mut row = vec![0u8; mask_row];
                for x in 0..w {
                    if img.get_pixel(x, y).0[3] == 0 {
                        row[(x / 8) as usize] |= 0x80 >> (x % 8);
                    }
                }
                b.extend_from_slice(&row);
            }
            blobs.push(b);
        }
    }
    let mut f = Vec::new();
    f.extend_from_slice(&[0, 0, 1, 0]);
    f.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len() as u32;
    for (img, blob) in images.iter().zip(&blobs) {
        let (w, h) = img.dimensions();
        f.push(if w >= 256 { 0 } else { w as u8 });
        f.push(if h >= 256 { 0 } else { h as u8 });
        f.extend_from_slice(&[0, 0]);
        f.extend_from_slice(&1u16.to_le_bytes());
        f.extend_from_slice(&32u16.to_le_bytes());
        f.extend_from_slice(&(blob.len() as u32).to_le_bytes());
        f.extend_from_slice(&offset.to_le_bytes());
        offset += blob.len() as u32;
    }
    for blob in &blobs {
        f.extend_from_slice(blob);
    }
    if let Some(d) = out.parent() {
        fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    fs::write(out, f).map_err(|e| format!("{}: {e}", out.display()))?;
    println!("ico  {}", out.display());
    Ok(())
}

// ---------------------------------------------------------------- icons 子命令

fn icons() -> R<()> {
    let d = PathBuf::from("design/icons");
    let pv = d.join("preview");
    fs::create_dir_all(&pv).map_err(|e| e.to_string())?;

    // (ICO 路径, [(尺寸, 源 SVG)])
    let sets: [(&str, Vec<(u32, &str)>); 3] = [
        (
            "assets/app.ico",
            vec![(16, "app-icon-small.svg"), (20, "app-icon-small.svg"), (24, "app-icon-small.svg"),
                 (32, "app-icon-small.svg"), (48, "app-icon.svg"), (256, "app-icon.svg")],
        ),
        (
            "assets/tray/tray.ico",
            vec![(16, "tray-16.svg"), (20, "tray.svg"), (24, "tray.svg"), (32, "tray.svg")],
        ),
        (
            "assets/tray/tray-night.ico",
            vec![(16, "tray-night-16.svg"), (20, "tray-night.svg"), (24, "tray-night.svg"), (32, "tray-night.svg")],
        ),
    ];
    for (ico, list) in &sets {
        let mut imgs = Vec::new();
        for (size, svg) in list {
            let img = render_svg(&d.join(svg), *size)?;
            let stem = Path::new(ico).file_stem().unwrap().to_string_lossy().to_string();
            img.save(pv.join(format!("{stem}-{size}.png"))).map_err(|e| e.to_string())?;
            imgs.push(img);
        }
        write_ico(Path::new(ico), &imgs)?;
    }

    // 大图预览 + 侧边栏 logo
    for (svg, size) in [("app-icon.svg", 512), ("app-icon-small.svg", 256), ("tray.svg", 256),
                        ("tray-night.svg", 256), ("tray-16.svg", 256), ("tray-night-16.svg", 256)] {
        let img = render_svg(&d.join(svg), size)?;
        let stem = svg.trim_end_matches(".svg");
        img.save(pv.join(format!("{stem}-big.png"))).map_err(|e| e.to_string())?;
    }
    for size in [32u32, 64, 256] {
        render_svg(Path::new("assets/logo.svg"), size)?
            .save(pv.join(format!("logo-{size}.png"))).map_err(|e| e.to_string())?;
    }

    // 小尺寸放大预览（最近邻 ×8），放在纸白和深色底上各一份，方便肉眼检查像素
    let mut sheet = RgbaImage::from_pixel(8 * (16 + 20 + 24 + 32 + 4 * 4) * 3, 8 * 32 * 2 + 64, Rgba([0, 0, 0, 0]));
    let bgs = [Rgba([0xFA, 0xF6, 0xEF, 255]), Rgba([0x26, 0x23, 0x22, 255])];
    let rows: [(&str, &[(u32, &str)]); 3] = [
        ("app", &[(16, "app-icon-small.svg"), (20, "app-icon-small.svg"), (24, "app-icon-small.svg"), (32, "app-icon-small.svg")]),
        ("tray", &[(16, "tray-16.svg"), (20, "tray.svg"), (24, "tray.svg"), (32, "tray.svg")]),
        ("night", &[(16, "tray-night-16.svg"), (20, "tray-night.svg"), (24, "tray-night.svg"), (32, "tray-night.svg")]),
    ];
    let col_w = 8 * (16 + 20 + 24 + 32 + 16);
    for (bi, bg) in bgs.iter().enumerate() {
        let y0 = bi as u32 * (8 * 32 + 64);
        for (ri, (_, list)) in rows.iter().enumerate() {
            let x0 = ri as u32 * col_w;
            for y in y0..(y0 + 8 * 32 + 32).min(sheet.height()) {
                for x in x0..x0 + col_w {
                    sheet.put_pixel(x, y, *bg);
                }
            }
            let mut x = x0 + 16;
            for (size, svg) in list.iter() {
                let small = render_svg(&d.join(svg), *size)?;
                let mut bgd = RgbaImage::from_pixel(*size, *size, *bg);
                imageops::overlay(&mut bgd, &small, 0, 0);
                let big = imageops::resize(&bgd, size * 8, size * 8, imageops::FilterType::Nearest);
                imageops::overlay(&mut sheet, &big, x as i64, (y0 + 16) as i64);
                x += size * 8 + 8;
            }
        }
    }
    sheet.save(pv.join("small-sizes-x8.png")).map_err(|e| e.to_string())?;
    println!("preview {}", pv.display());
    Ok(())
}

// ---------------------------------------------------------------- 插画处理

fn load(p: &str) -> R<RgbaImage> {
    Ok(image::open(p).map_err(|e| format!("{p}: {e}"))?.to_rgba8())
}

/// 去掉生图留下的低 alpha 杂点和孤立小块。
fn clean(img: &mut RgbaImage) {
    let (w, h) = img.dimensions();
    let solid = |p: &Rgba<u8>| p.0[3] >= 24;
    let mut label = vec![0u32; (w * h) as usize];
    let mut sizes = vec![0usize];
    let mut stack = Vec::new();
    for start in 0..(w * h) {
        if label[start as usize] != 0 || !solid(img.get_pixel(start % w, start / w)) {
            continue;
        }
        let id = sizes.len() as u32;
        let mut n = 0;
        stack.push(start);
        label[start as usize] = id;
        while let Some(i) = stack.pop() {
            n += 1;
            let (x, y) = (i % w, i / w);
            let mut nb = |nx: u32, ny: u32| {
                let j = ny * w + nx;
                if label[j as usize] == 0 && solid(img.get_pixel(nx, ny)) {
                    label[j as usize] = id;
                    stack.push(j);
                }
            };
            if x > 0 { nb(x - 1, y) }
            if x + 1 < w { nb(x + 1, y) }
            if y > 0 { nb(x, y - 1) }
            if y + 1 < h { nb(x, y + 1) }
        }
        sizes.push(n);
    }
    // 小于画布 0.01% 的连通块视为杂点
    let min = ((w * h) as usize / 10_000).max(16);
    for i in 0..(w * h) {
        let l = label[i as usize];
        let p = img.get_pixel_mut(i % w, i / w);
        let keep = if l == 0 {
            // 低 alpha 像素：只保留紧贴实体的抗锯齿边
            p.0[3] >= 8 && near_solid(&label, &sizes, min, w, h, i)
        } else {
            sizes[l as usize] >= min
        };
        if !keep {
            *p = Rgba([0, 0, 0, 0]);
        } else if p.0[3] >= 248 {
            // 生图的「不透明」区域 alpha 常是 253/254，统一拉到 255
            p.0[3] = 255;
        }
    }
}

fn near_solid(label: &[u32], sizes: &[usize], min: usize, w: u32, h: u32, i: u32) -> bool {
    let (x, y) = ((i % w) as i64, (i / w) as i64);
    for dy in -2..=2i64 {
        for dx in -2..=2i64 {
            let (nx, ny) = (x + dx, y + dy);
            if nx < 0 || ny < 0 || nx >= w as i64 || ny >= h as i64 {
                continue;
            }
            let l = label[(ny * w as i64 + nx) as usize];
            if l != 0 && sizes[l as usize] >= min {
                return true;
            }
        }
    }
    false
}

fn bbox(img: &RgbaImage) -> Option<(u32, u32, u32, u32)> {
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for (x, y, p) in img.enumerate_pixels() {
        if p.0[3] > 0 {
            x0 = x0.min(x); y0 = y0.min(y); x1 = x1.max(x); y1 = y1.max(y);
        }
    }
    (x0 != u32::MAX).then(|| (x0, y0, x1 - x0 + 1, y1 - y0 + 1))
}

/// 在预乘 alpha 空间里缩放，避免透明像素的颜色渗到边缘（f32 图像的取值范围是 0..1）。
fn resize_premul(img: &RgbaImage, w: u32, h: u32) -> RgbaImage {
    let mut pm = image::Rgba32FImage::new(img.width(), img.height());
    for (x, y, p) in img.enumerate_pixels() {
        let a = p.0[3] as f32 / 255.0;
        pm.put_pixel(x, y, Rgba([p.0[0] as f32 / 255.0 * a, p.0[1] as f32 / 255.0 * a, p.0[2] as f32 / 255.0 * a, a]));
    }
    let r = imageops::resize(&pm, w, h, imageops::FilterType::Lanczos3);
    let mut out = RgbaImage::new(w, h);
    for (x, y, p) in r.enumerate_pixels() {
        let a = p.0[3].clamp(0.0, 1.0);
        let c = |v: f32| if a > 0.0 { (v / a * 255.0).round().clamp(0.0, 255.0) as u8 } else { 0 };
        out.put_pixel(x, y, Rgba([c(p.0[0]), c(p.0[1]), c(p.0[2]), { let a8 = (a * 255.0).round() as u8; if a8 >= 252 { 255 } else { a8 } }]));
    }
    out
}

fn illus(src: &str, dir: &str, name: Option<&str>) -> R<()> {
    let mut img = load(src)?;
    clean(&mut img);
    let (x, y, w, h) = bbox(&img).ok_or("图片是全透明的")?;
    let crop = imageops::crop_imm(&img, x, y, w, h).to_image();
    let name = name.map(str::to_owned).unwrap_or_else(|| {
        Path::new(src).file_stem().unwrap().to_string_lossy().into_owned()
    });
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    for (suffix, th) in [("@2x", 240u32), ("", 120)] {
        let tw = ((w as f64 * th as f64 / h as f64).round() as u32).max(1);
        let out = Path::new(dir).join(format!("{name}{suffix}.png"));
        resize_premul(&crop, tw, th).save(&out).map_err(|e| e.to_string())?;
        println!("{}  {tw}x{th}", out.display());
    }
    Ok(())
}

fn cutout(input: &str, output: &str, tol: u8) -> R<()> {
    let mut img = load(input)?;
    let (w, h) = img.dimensions();
    // 以四角的平均色作为背景色（纸白 #FAF6EF 或白色）
    let corners = [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)];
    let mut bg = [0u32; 3];
    for (x, y) in corners {
        let p = img.get_pixel(x, y).0;
        for c in 0..3 { bg[c] += p[c] as u32 }
    }
    let bg = bg.map(|v| (v / 4) as i32);
    let dist = |p: &Rgba<u8>| (0..3).map(|c| (p.0[c] as i32 - bg[c]).abs()).max().unwrap() as u8;
    let mut seen = vec![false; (w * h) as usize];
    let mut stack: Vec<(u32, u32)> = Vec::new();
    for x in 0..w { stack.push((x, 0)); stack.push((x, h - 1)); }
    for y in 0..h { stack.push((0, y)); stack.push((w - 1, y)); }
    while let Some((x, y)) = stack.pop() {
        let i = (y * w + x) as usize;
        if seen[i] { continue }
        let d = dist(img.get_pixel(x, y));
        if d > tol * 2 { continue }
        seen[i] = true;
        let p = img.get_pixel_mut(x, y);
        if d <= tol {
            p.0[3] = 0;
            if x > 0 { stack.push((x - 1, y)) }
            if x + 1 < w { stack.push((x + 1, y)) }
            if y > 0 { stack.push((x, y - 1)) }
            if y + 1 < h { stack.push((x, y + 1)) }
        } else {
            // 过渡带：按与背景的距离给部分 alpha，柔化边缘
            let a = ((d - tol) as u32 * 255 / tol as u32).min(255) as u8;
            p.0[3] = p.0[3].min(a);
        }
    }
    img.save(output).map_err(|e| e.to_string())?;
    println!("cutout {output}");
    Ok(())
}

fn alpha_stats(p: &str) {
    match load(p) {
        Ok(img) => {
            let n = (img.width() * img.height()) as f64;
            let (mut clear, mut part) = (0u32, 0u32);
            for px in img.pixels() {
                match px.0[3] { 0 => clear += 1, 255 => {}, _ => part += 1 }
            }
            println!("{p}: {}x{} 透明 {:.1}% 半透明 {:.1}% 角点 alpha {}",
                img.width(), img.height(), clear as f64 / n * 100.0, part as f64 / n * 100.0,
                img.get_pixel(0, 0).0[3]);
        }
        Err(e) => eprintln!("{e}"),
    }
}

// ---------------------------------------------------------------- Inno Setup 向导图

/// 纸白，和 DESIGN.md 的浅色背景 token 一致。
const PAPER: [u8; 3] = [0xFA, 0xF6, 0xEF];

/// 把透明插画按 (宽占比, 高占比) 等比缩放进 w×h 的纸白画布，水平居中，垂直中心落在 `cy` 比例处。
fn compose(src: &RgbaImage, w: u32, h: u32, max_w: f64, max_h: f64, cy: f64) -> RgbaImage {
    let (sw, sh) = src.dimensions();
    let s = (w as f64 * max_w / sw as f64).min(h as f64 * max_h / sh as f64);
    let (tw, th) = (((sw as f64 * s).round() as u32).max(1), ((sh as f64 * s).round() as u32).max(1));
    let art = resize_premul(src, tw, th);
    let ox = (w - tw) / 2;
    let oy = ((h as f64 * cy - th as f64 / 2.0).round().max(0.0) as u32).min(h - th);
    let mut out = RgbaImage::from_pixel(w, h, Rgba([PAPER[0], PAPER[1], PAPER[2], 255]));
    for (x, y, p) in art.enumerate_pixels() {
        let a = p.0[3] as u32;
        let d = out.get_pixel_mut(ox + x, oy + y);
        for c in 0..3 {
            d.0[c] = ((p.0[c] as u32 * a + PAPER[c] as u32 * (255 - a) + 127) / 255) as u8;
        }
    }
    out
}

/// 写 24 位无压缩 BMP（Inno Setup 对 32 位 BMP 的 alpha 支持有版本差异，24 位最稳）。
fn write_bmp24(out: &Path, img: &RgbaImage) -> R<()> {
    let (w, h) = img.dimensions();
    let row = (w * 3 + 3) / 4 * 4;
    let data_len = row * h;
    let mut b = Vec::with_capacity(54 + data_len as usize);
    b.extend_from_slice(b"BM");
    b.extend_from_slice(&(54 + data_len).to_le_bytes());
    b.extend_from_slice(&[0u8; 4]);
    b.extend_from_slice(&54u32.to_le_bytes());
    b.extend_from_slice(&40u32.to_le_bytes());
    b.extend_from_slice(&(w as i32).to_le_bytes());
    b.extend_from_slice(&(h as i32).to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&24u16.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    b.extend_from_slice(&data_len.to_le_bytes());
    b.extend_from_slice(&2835i32.to_le_bytes());
    b.extend_from_slice(&2835i32.to_le_bytes());
    b.extend_from_slice(&[0u8; 8]);
    for y in (0..h).rev() {
        for x in 0..w {
            let p = img.get_pixel(x, y).0;
            b.extend_from_slice(&[p[2], p[1], p[0]]);
        }
        b.extend(std::iter::repeat_n(0u8, (row - w * 3) as usize));
    }
    fs::write(out, b).map_err(|e| format!("{}: {e}", out.display()))?;
    println!("{}  {w}x{h}", out.display());
    Ok(())
}

fn load_art(p: &str) -> R<RgbaImage> {
    let mut img = load(p)?;
    clean(&mut img);
    let (x, y, w, h) = bbox(&img).ok_or("图片是全透明的")?;
    Ok(imageops::crop_imm(&img, x, y, w, h).to_image())
}

fn wizard(big: &str, small: &str) -> R<()> {
    let big = load_art(big)?;
    let small = load_art(small)?;
    let dir = Path::new("installer");
    let pv = dir.join("preview");
    fs::create_dir_all(&pv).map_err(|e| e.to_string())?;
    // (文件名, 源, 宽, 高, 宽占比, 高占比, 垂直中心)
    let jobs = [
        ("wizard-image", &big, 164u32, 314u32, 0.72, 0.40, 0.56),
        ("wizard-image@2x", &big, 328, 628, 0.72, 0.40, 0.56),
        ("wizard-small", &small, 55, 55, 0.84, 0.84, 0.5),
        ("wizard-small@2x", &small, 110, 110, 0.84, 0.84, 0.5),
    ];
    for (name, src, w, h, mw, mh, cy) in jobs {
        let img = compose(src, w, h, mw, mh, cy);
        write_bmp24(&dir.join(format!("{name}.bmp")), &img)?;
        img.save(pv.join(format!("{name}.png"))).map_err(|e| e.to_string())?;
    }
    Ok(())
}
