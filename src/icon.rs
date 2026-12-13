//! 应用图标：圆角方块 + 闪电（加速），按“加速是否开启”输出彩色或灰色两套像素
//! 纯代码绘制，不依赖图片文件，窗口图标、托盘图标、界面标题栏共用同一套形状

/// 闪电轮廓（单位坐标 0..1）
const BOLT: [(f32, f32); 7] = [
    (0.60, 0.06),
    (0.24, 0.55),
    (0.45, 0.55),
    (0.36, 0.94),
    (0.76, 0.42),
    (0.54, 0.42),
    (0.70, 0.06),
];

fn inside_rounded_rect(x: f32, y: f32) -> bool {
    let (min, max, radius) = (0.04_f32, 0.96_f32, 0.22_f32);
    if x < min || x > max || y < min || y > max {
        return false;
    }
    let cx = x.clamp(min + radius, max - radius);
    let cy = y.clamp(min + radius, max - radius);
    let (dx, dy) = (x - cx, y - cy);
    dx * dx + dy * dy <= radius * radius
}

/// 射线法判断点是否在闪电多边形内
fn inside_bolt(x: f32, y: f32) -> bool {
    let mut inside = false;
    let n = BOLT.len();
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = BOLT[i];
        let (xj, yj) = BOLT[j];
        if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// 4×4 超采样抗锯齿。返回未预乘的 RGBA，行序自上而下。
pub fn rgba(size: u32, active: bool) -> Vec<u8> {
    let (top, bottom, bolt) = if active {
        ([0x3B_u8, 0x82, 0xF6], [0x1D, 0x4E, 0xD8], [0xFF, 0xFF, 0xFF])
    } else {
        ([0xA3, 0xA9, 0xB4], [0x6B, 0x72, 0x80], [0xF3, 0xF4, 0xF6])
    };
    let ss = 4_u32;
    let samples = (ss * ss) as f32;
    let mut out = vec![0_u8; (size * size * 4) as usize];
    for py in 0..size {
        for px in 0..size {
            let (mut bg, mut fg) = (0.0_f32, 0.0_f32);
            for sy in 0..ss {
                for sx in 0..ss {
                    let x = (px as f32 + (sx as f32 + 0.5) / ss as f32) / size as f32;
                    let y = (py as f32 + (sy as f32 + 0.5) / ss as f32) / size as f32;
                    if inside_rounded_rect(x, y) {
                        bg += 1.0;
                        if inside_bolt(x, y) {
                            fg += 1.0;
                        }
                    }
                }
            }
            if bg == 0.0 {
                continue;
            }
            let t = (py as f32 + 0.5) / size as f32;
            let bolt_ratio = fg / bg;
            let idx = ((py * size + px) * 4) as usize;
            for channel in 0..3 {
                let base = top[channel] as f32 + (bottom[channel] as f32 - top[channel] as f32) * t;
                out[idx + channel] = (base + (bolt[channel] as f32 - base) * bolt_ratio).round() as u8;
            }
            out[idx + 3] = (bg / samples * 255.0).round() as u8;
        }
    }
    out
}

/// Windows 图标位图要求预乘 alpha，并按 BGRA 排列
pub fn premultiplied_bgra(size: u32, active: bool) -> Vec<u8> {
    let src = rgba(size, active);
    let mut out = vec![0_u8; src.len()];
    for (dst, px) in out.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
        let alpha = px[3] as u32;
        dst[0] = (px[2] as u32 * alpha / 255) as u8;
        dst[1] = (px[1] as u32 * alpha / 255) as u8;
        dst[2] = (px[0] as u32 * alpha / 255) as u8;
        dst[3] = px[3];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_has_transparent_corners_and_solid_center() {
        let px = rgba(32, true);
        let at = |x: u32, y: u32| &px[((y * 32 + x) * 4) as usize..((y * 32 + x) * 4 + 4) as usize];
        assert_eq!(at(0, 0)[3], 0, "圆角外应是透明的");
        assert_eq!(at(16, 16)[3], 255, "中心应是不透明的");
        // 开启态是蓝色系，关闭态是灰色系（三个通道接近）
        let center = at(10, 24);
        assert!(center[2] > center[0] + 40, "开启态应以蓝色为主");
        let off = rgba(32, false);
        let off_center = &off[((24 * 32 + 10) * 4) as usize..((24 * 32 + 10) * 4 + 4) as usize];
        let spread = off_center[0].abs_diff(off_center[2]);
        assert!(spread < 24, "关闭态三通道应接近，表现为灰色");
    }
}
