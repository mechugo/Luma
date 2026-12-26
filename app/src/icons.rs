//! Ícones desenhados na hora (bolinha de cor do menu e ícone da bandeja).

use tauri::image::Image;

fn put(buf: &mut [u8], size: u32, x: u32, y: u32, rgb: (u8, u8, u8), a: f32) {
    if a <= 0.0 {
        return;
    }
    let i = ((y * size + x) * 4) as usize;
    let a = a.min(1.0);
    // "over" sobre o que já está lá (premultiplica simples)
    let old_a = buf[i + 3] as f32 / 255.0;
    let out_a = a + old_a * (1.0 - a);
    let mix = |new: u8, old: u8| -> u8 {
        if out_a <= 0.0 {
            return 0;
        }
        ((new as f32 * a + old as f32 * old_a * (1.0 - a)) / out_a).round() as u8
    };
    buf[i] = mix(rgb.0, buf[i]);
    buf[i + 1] = mix(rgb.1, buf[i + 1]);
    buf[i + 2] = mix(rgb.2, buf[i + 2]);
    buf[i + 3] = (out_a * 255.0).round() as u8;
}

/// Círculo com borda suave. `ring` > 0 desenha só o contorno com essa espessura.
fn circle(buf: &mut [u8], size: u32, r: f32, rgb: (u8, u8, u8), alpha: f32, ring: f32) {
    let c = size as f32 / 2.0;
    for y in 0..size {
        for x in 0..size {
            let d = ((x as f32 + 0.5 - c).powi(2) + (y as f32 + 0.5 - c).powi(2)).sqrt();
            let outer = (r - d + 0.5).clamp(0.0, 1.0);
            let a = if ring > 0.0 {
                let inner = (d - (r - ring) + 0.5).clamp(0.0, 1.0);
                outer * inner
            } else {
                outer
            };
            put(buf, size, x, y, rgb, a * alpha);
        }
    }
}

/// Bolinha colorida para os itens do menu da bandeja.
pub fn dot(rgb: (u8, u8, u8)) -> Image<'static> {
    let size = 32;
    let mut buf = vec![0u8; (size * size * 4) as usize];
    circle(&mut buf, size, 13.0, rgb, 1.0, 0.0);
    circle(&mut buf, size, 13.0, (0, 0, 0), 0.18, 1.2);
    Image::new_owned(buf, size, size)
}

/// Ícone da bandeja: lâmpada acesa na cor atual, ou apagada (contorno).
pub fn tray(rgb: Option<(u8, u8, u8)>) -> Image<'static> {
    let size = 32;
    let mut buf = vec![0u8; (size * size * 4) as usize];
    match rgb {
        Some(c) => {
            circle(&mut buf, size, 15.5, c, 0.35, 0.0); // brilho
            circle(&mut buf, size, 11.5, c, 1.0, 0.0);
            circle(&mut buf, size, 11.5, (255, 255, 255), 0.55, 1.6);
            // reflexo
            let mut hl = vec![0u8; (size * size * 4) as usize];
            circle(&mut hl, size, 4.0, (255, 255, 255), 0.7, 0.0);
            for y in 0..size {
                for x in 0..size {
                    let sx = x as i32 + 4;
                    let sy = y as i32 + 4;
                    if sx < size as i32 && sy < size as i32 {
                        let j = ((sy as u32 * size + sx as u32) * 4) as usize;
                        let a = hl[j + 3] as f32 / 255.0;
                        put(&mut buf, size, x, y, (255, 255, 255), a * 0.8);
                    }
                }
            }
        }
        None => {
            circle(&mut buf, size, 11.5, (200, 200, 205), 0.25, 0.0);
            circle(&mut buf, size, 11.5, (235, 235, 240), 0.95, 2.2);
        }
    }
    Image::new_owned(buf, size, size)
}
