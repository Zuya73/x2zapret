//! Full-screen gradients and contrast references are drawn in the window's back buffer.
use super::*;
pub(super) fn draw(dc: HDC, bounds: RECT, pattern: usize) -> bool {
    let steps = match pattern {
        0 => 256,
        1 => 16,
        2 => bounds.right,
        _ => return false,
    };
    for i in 0..steps {
        let levels = [
            0, 2, 4, 8, 12, 16, 24, 32, 223, 231, 239, 243, 247, 251, 253, 255,
        ];
        let value = match pattern {
            0 => i,
            1 => levels[i as usize],
            _ => {
                if i % 2 == 0 {
                    0
                } else {
                    255
                }
            }
        };
        let left = i * bounds.right / steps;
        let right = (i + 1) * bounds.right / steps;
        if right > left {
            unsafe {
                SetDCBrushColor(dc, value as u32 * 0x010101);
                if FillRect(
                    dc,
                    &RECT {
                        left,
                        right,
                        ..bounds
                    },
                    GetStockObject(DC_BRUSH),
                ) == 0
                {
                    return false;
                }
            }
        }
    }
    true
}
