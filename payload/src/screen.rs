/// Visible circle and inset ring, measured on the watch with bezel clearance.
pub const SAFE_R: i32 = 68;
pub const RING: (i32, i32, i32) = (212, 43, 64); // doubled centre and radius

/// Check all four corners against the visible circle and the nearest point
/// of the box against the inset ring.
pub fn box_ok(x0: i32, y0: i32, x1: i32, y1: i32) -> bool {
    for (x, y) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
        let (dx, dy) = (2 * x - 128, 2 * y - 128);
        if dx * dx + dy * dy > 4 * SAFE_R * SAFE_R {
            return false;
        }
    }
    let nx = RING.0.clamp(2 * x0, 2 * x1) - RING.0;
    let ny = RING.1.clamp(2 * y0, 2 * y1) - RING.1;
    nx * nx + ny * ny >= RING.2 * RING.2
}
