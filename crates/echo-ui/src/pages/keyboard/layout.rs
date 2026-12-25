//! ANSI 键盘布局的静态表：每个键的位置、尺寸（单位 u = 一个标准键宽）、标签和对应的虚拟键码。
//!
//! daemon 记录的是规范化后的左右修饰键（`VK_LSHIFT` / `VK_RSHIFT`、`VK_LCONTROL` / `VK_RCONTROL`、
//! `VK_LMENU` / `VK_RMENU`，见 echo-daemon `keys::normalize_vk`）；旧数据或其他来源可能是通用的
//! `VK_SHIFT` / `VK_CONTROL` / `VK_MENU`，这些归到左侧键上，保证两种都能落到键盘上。
//!
//! 小键盘的 Enter 在 Raw Input 里和主键盘 Enter 是同一个 VK（只差 E0 标志，daemon 不区分），
//! 所以小键盘 Enter 不挂键码，热力全部算在主键盘 Enter 上。

// 总尺寸写死在 ui/components/keyboard-heatmap.slint 里（width-main / width-full / height-u），这里只用于测试校验。

/// 主键区 + 导航区的总宽（u），不含小键盘
#[cfg(test)]
pub const WIDTH_MAIN: f32 = 18.25;
/// 含小键盘的总宽（u）
#[cfg(test)]
pub const WIDTH_FULL: f32 = 22.5;
/// 总高（u）：功能键行 + 0.25 间隔 + 5 行
#[cfg(test)]
pub const HEIGHT: f32 = 6.25;

/// 键所在的分区（小键盘在窄窗口时隐藏）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zone {
    Main,
    Numpad,
}

#[derive(Debug, Clone, Copy)]
pub struct KeyDef {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// 键帽上的字
    pub label: &'static str,
    /// tooltip 里的名字
    pub name: &'static str,
    /// 计入这个键的虚拟键码（空 = 不统计）
    pub vks: &'static [u16],
    pub zone: Zone,
}

const fn k(
    x: f32,
    y: f32,
    w: f32,
    label: &'static str,
    name: &'static str,
    vks: &'static [u16],
) -> KeyDef {
    KeyDef {
        x,
        y,
        w,
        h: 1.0,
        label,
        name,
        vks,
        zone: Zone::Main,
    }
}

const fn n(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    label: &'static str,
    name: &'static str,
    vks: &'static [u16],
) -> KeyDef {
    KeyDef {
        x,
        y,
        w,
        h,
        label,
        name,
        vks,
        zone: Zone::Numpad,
    }
}

/// 主键区五行的 y
const R1: f32 = 1.25;
const R2: f32 = 2.25;
const R3: f32 = 3.25;
const R4: f32 = 4.25;
const R5: f32 = 5.25;
/// 导航区 / 方向键的起点
const NAV: f32 = 15.25;
/// 小键盘的起点
const PAD: f32 = 18.5;

pub static KEYS: &[KeyDef] = &[
    // ---------------------------------------------------------------- 功能键行
    k(0.0, 0.0, 1.0, "Esc", "Esc", &[0x1B]),
    k(2.0, 0.0, 1.0, "F1", "F1", &[0x70]),
    k(3.0, 0.0, 1.0, "F2", "F2", &[0x71]),
    k(4.0, 0.0, 1.0, "F3", "F3", &[0x72]),
    k(5.0, 0.0, 1.0, "F4", "F4", &[0x73]),
    k(6.5, 0.0, 1.0, "F5", "F5", &[0x74]),
    k(7.5, 0.0, 1.0, "F6", "F6", &[0x75]),
    k(8.5, 0.0, 1.0, "F7", "F7", &[0x76]),
    k(9.5, 0.0, 1.0, "F8", "F8", &[0x77]),
    k(11.0, 0.0, 1.0, "F9", "F9", &[0x78]),
    k(12.0, 0.0, 1.0, "F10", "F10", &[0x79]),
    k(13.0, 0.0, 1.0, "F11", "F11", &[0x7A]),
    k(14.0, 0.0, 1.0, "F12", "F12", &[0x7B]),
    k(NAV, 0.0, 1.0, "PrtSc", "Print Screen", &[0x2C]),
    k(NAV + 1.0, 0.0, 1.0, "ScrLk", "Scroll Lock", &[0x91]),
    k(NAV + 2.0, 0.0, 1.0, "Pause", "Pause", &[0x13]),
    // ---------------------------------------------------------------- 数字行
    k(0.0, R1, 1.0, "`", "`", &[0xC0]),
    k(1.0, R1, 1.0, "1", "1", &[0x31]),
    k(2.0, R1, 1.0, "2", "2", &[0x32]),
    k(3.0, R1, 1.0, "3", "3", &[0x33]),
    k(4.0, R1, 1.0, "4", "4", &[0x34]),
    k(5.0, R1, 1.0, "5", "5", &[0x35]),
    k(6.0, R1, 1.0, "6", "6", &[0x36]),
    k(7.0, R1, 1.0, "7", "7", &[0x37]),
    k(8.0, R1, 1.0, "8", "8", &[0x38]),
    k(9.0, R1, 1.0, "9", "9", &[0x39]),
    k(10.0, R1, 1.0, "0", "0", &[0x30]),
    k(11.0, R1, 1.0, "-", "-", &[0xBD]),
    k(12.0, R1, 1.0, "=", "=", &[0xBB]),
    k(13.0, R1, 2.0, "Backspace", "Backspace", &[0x08]),
    k(NAV, R1, 1.0, "Ins", "Insert", &[0x2D]),
    k(NAV + 1.0, R1, 1.0, "Home", "Home", &[0x24]),
    k(NAV + 2.0, R1, 1.0, "PgUp", "Page Up", &[0x21]),
    // ---------------------------------------------------------------- Q 行
    k(0.0, R2, 1.5, "Tab", "Tab", &[0x09]),
    k(1.5, R2, 1.0, "Q", "Q", &[0x51]),
    k(2.5, R2, 1.0, "W", "W", &[0x57]),
    k(3.5, R2, 1.0, "E", "E", &[0x45]),
    k(4.5, R2, 1.0, "R", "R", &[0x52]),
    k(5.5, R2, 1.0, "T", "T", &[0x54]),
    k(6.5, R2, 1.0, "Y", "Y", &[0x59]),
    k(7.5, R2, 1.0, "U", "U", &[0x55]),
    k(8.5, R2, 1.0, "I", "I", &[0x49]),
    k(9.5, R2, 1.0, "O", "O", &[0x4F]),
    k(10.5, R2, 1.0, "P", "P", &[0x50]),
    k(11.5, R2, 1.0, "[", "[", &[0xDB]),
    k(12.5, R2, 1.0, "]", "]", &[0xDD]),
    k(13.5, R2, 1.5, "\\", "\\", &[0xDC]),
    k(NAV, R2, 1.0, "Del", "Delete", &[0x2E]),
    k(NAV + 1.0, R2, 1.0, "End", "End", &[0x23]),
    k(NAV + 2.0, R2, 1.0, "PgDn", "Page Down", &[0x22]),
    // ---------------------------------------------------------------- A 行
    k(0.0, R3, 1.75, "Caps", "Caps Lock", &[0x14]),
    k(1.75, R3, 1.0, "A", "A", &[0x41]),
    k(2.75, R3, 1.0, "S", "S", &[0x53]),
    k(3.75, R3, 1.0, "D", "D", &[0x44]),
    k(4.75, R3, 1.0, "F", "F", &[0x46]),
    k(5.75, R3, 1.0, "G", "G", &[0x47]),
    k(6.75, R3, 1.0, "H", "H", &[0x48]),
    k(7.75, R3, 1.0, "J", "J", &[0x4A]),
    k(8.75, R3, 1.0, "K", "K", &[0x4B]),
    k(9.75, R3, 1.0, "L", "L", &[0x4C]),
    k(10.75, R3, 1.0, ";", ";", &[0xBA]),
    k(11.75, R3, 1.0, "'", "'", &[0xDE]),
    k(12.75, R3, 2.25, "Enter", "Enter", &[0x0D]),
    // ---------------------------------------------------------------- Z 行
    k(0.0, R4, 2.25, "Shift", "左 Shift", &[0xA0, 0x10]),
    k(2.25, R4, 1.0, "Z", "Z", &[0x5A]),
    k(3.25, R4, 1.0, "X", "X", &[0x58]),
    k(4.25, R4, 1.0, "C", "C", &[0x43]),
    k(5.25, R4, 1.0, "V", "V", &[0x56]),
    k(6.25, R4, 1.0, "B", "B", &[0x42]),
    k(7.25, R4, 1.0, "N", "N", &[0x4E]),
    k(8.25, R4, 1.0, "M", "M", &[0x4D]),
    k(9.25, R4, 1.0, ",", ",", &[0xBC]),
    k(10.25, R4, 1.0, ".", ".", &[0xBE]),
    k(11.25, R4, 1.0, "/", "/", &[0xBF]),
    k(12.25, R4, 2.75, "Shift", "右 Shift", &[0xA1]),
    k(NAV + 1.0, R4, 1.0, "↑", "↑", &[0x26]),
    // ---------------------------------------------------------------- 空格行
    k(0.0, R5, 1.25, "Ctrl", "左 Ctrl", &[0xA2, 0x11]),
    k(1.25, R5, 1.25, "Win", "左 Win", &[0x5B]),
    k(2.5, R5, 1.25, "Alt", "左 Alt", &[0xA4, 0x12]),
    k(3.75, R5, 6.25, "", "空格", &[0x20]),
    k(10.0, R5, 1.25, "Alt", "右 Alt", &[0xA5]),
    k(11.25, R5, 1.25, "Win", "右 Win", &[0x5C]),
    k(12.5, R5, 1.25, "Menu", "Menu", &[0x5D]),
    k(13.75, R5, 1.25, "Ctrl", "右 Ctrl", &[0xA3]),
    k(NAV, R5, 1.0, "←", "←", &[0x25]),
    k(NAV + 1.0, R5, 1.0, "↓", "↓", &[0x28]),
    k(NAV + 2.0, R5, 1.0, "→", "→", &[0x27]),
    // ---------------------------------------------------------------- 小键盘
    n(PAD, R1, 1.0, 1.0, "Num", "Num Lock", &[0x90]),
    n(PAD + 1.0, R1, 1.0, 1.0, "/", "小键盘 /", &[0x6F]),
    n(PAD + 2.0, R1, 1.0, 1.0, "*", "小键盘 *", &[0x6A]),
    n(PAD + 3.0, R1, 1.0, 1.0, "-", "小键盘 -", &[0x6D]),
    n(PAD, R2, 1.0, 1.0, "7", "小键盘 7", &[0x67]),
    n(PAD + 1.0, R2, 1.0, 1.0, "8", "小键盘 8", &[0x68]),
    n(PAD + 2.0, R2, 1.0, 1.0, "9", "小键盘 9", &[0x69]),
    n(PAD + 3.0, R2, 1.0, 2.0, "+", "小键盘 +", &[0x6B]),
    n(PAD, R3, 1.0, 1.0, "4", "小键盘 4", &[0x64]),
    n(PAD + 1.0, R3, 1.0, 1.0, "5", "小键盘 5", &[0x65]),
    n(PAD + 2.0, R3, 1.0, 1.0, "6", "小键盘 6", &[0x66]),
    n(PAD, R4, 1.0, 1.0, "1", "小键盘 1", &[0x61]),
    n(PAD + 1.0, R4, 1.0, 1.0, "2", "小键盘 2", &[0x62]),
    n(PAD + 2.0, R4, 1.0, 1.0, "3", "小键盘 3", &[0x63]),
    n(PAD + 3.0, R4, 1.0, 2.0, "Enter", "小键盘 Enter", &[]),
    n(PAD, R5, 2.0, 1.0, "0", "小键盘 0", &[0x60]),
    n(PAD + 2.0, R5, 1.0, 1.0, ".", "小键盘 .", &[0x6E]),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn main_rows_are_fifteen_units_wide() {
        for y in [R1, R2, R3, R4, R5] {
            let w: f32 = KEYS
                .iter()
                .filter(|k| k.y == y && k.x < 15.0)
                .map(|k| k.w)
                .sum();
            assert!((w - 15.0).abs() < 1e-4, "row {y}: {w}");
        }
    }

    #[test]
    fn keys_fit_and_do_not_overlap() {
        for (i, a) in KEYS.iter().enumerate() {
            let right = if a.zone == Zone::Main {
                WIDTH_MAIN
            } else {
                WIDTH_FULL
            };
            assert!(a.x + a.w <= right + 1e-4 && a.y + a.h <= HEIGHT + 1e-4);
            for b in &KEYS[i + 1..] {
                let overlap = a.x < b.x + b.w - 1e-4
                    && b.x < a.x + a.w - 1e-4
                    && a.y < b.y + b.h - 1e-4
                    && b.y < a.y + a.h - 1e-4;
                assert!(!overlap, "{} / {}", a.name, b.name);
            }
        }
    }

    #[test]
    fn each_vk_maps_to_one_key() {
        let mut seen = std::collections::HashSet::new();
        for key in KEYS {
            for vk in key.vks {
                assert!(seen.insert(*vk), "vk {vk:#x} 出现了两次");
            }
        }
        // 左右修饰键两种记录方式都能映射
        for vk in [0x10, 0xA0, 0xA1, 0x11, 0xA2, 0xA3, 0x12, 0xA4, 0xA5] {
            assert!(seen.contains(&vk), "{vk:#x}");
        }
    }
}
