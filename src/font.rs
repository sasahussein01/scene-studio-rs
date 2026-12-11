//! A five by seven pixel font, enough to label a toolbar and print the
//! version. Each glyph is five columns; bit 0 of a column is the top row.

/// Column masks for a character, or None if it is not in the font.
pub fn glyph(c: char) -> Option<[u8; 5]> {
    let cols = match c.to_ascii_uppercase() {
        'A' => [126, 9, 9, 9, 126],
        'B' => [127, 73, 73, 73, 54],
        'C' => [62, 65, 65, 65, 34],
        'D' => [127, 65, 65, 65, 62],
        'E' => [127, 73, 73, 73, 65],
        'F' => [127, 9, 9, 9, 1],
        'G' => [62, 65, 73, 73, 58],
        'H' => [127, 8, 8, 8, 127],
        'I' => [0, 65, 127, 65, 0],
        'J' => [32, 64, 65, 63, 1],
        'K' => [127, 8, 20, 34, 65],
        'L' => [127, 64, 64, 64, 64],
        'M' => [127, 2, 4, 2, 127],
        'N' => [127, 2, 4, 8, 127],
        'O' => [62, 65, 65, 65, 62],
        'P' => [127, 9, 9, 9, 6],
        'Q' => [62, 65, 81, 33, 94],
        'R' => [127, 9, 25, 41, 70],
        'S' => [70, 73, 73, 73, 49],
        'T' => [1, 1, 127, 1, 1],
        'U' => [63, 64, 64, 64, 63],
        'V' => [31, 32, 64, 32, 31],
        'W' => [127, 32, 24, 32, 127],
        'X' => [99, 20, 8, 20, 99],
        'Y' => [3, 4, 120, 4, 3],
        'Z' => [97, 81, 73, 69, 67],
        '0' => [62, 81, 73, 69, 62],
        '1' => [0, 66, 127, 64, 0],
        '2' => [66, 97, 81, 73, 70],
        '3' => [65, 73, 73, 73, 54],
        '4' => [24, 20, 18, 127, 16],
        '5' => [39, 69, 69, 69, 57],
        '6' => [60, 74, 73, 73, 48],
        '7' => [1, 113, 9, 5, 3],
        '8' => [54, 73, 73, 73, 54],
        '9' => [6, 73, 73, 41, 30],
        '.' => [0, 96, 96, 0, 0],
        '-' => [8, 8, 8, 8, 8],
        '+' => [8, 8, 62, 8, 8],
        '/' => [64, 48, 8, 6, 1],
        ':' => [0, 54, 54, 0, 0],
        ' ' => [0, 0, 0, 0, 0],
        _ => return None,
    };
    Some(cols)
}

/// The solid rectangles that make up a string, as (x, y, w, h), with the set
/// pixels of a column merged into one rectangle.
///
/// For painting text where no shader is available: straight into a window
/// buffer, or with the scissor rectangle. Characters the font does not have
/// are skipped and leave their space, so a message still lands.
pub fn runs(text: &str, x: f32, y: f32, px: f32) -> Vec<(f32, f32, f32, f32)> {
    let mut out = Vec::new();
    let mut cx = x;
    for c in text.chars() {
        if let Some(cols) = glyph(c) {
            for (col, mask) in cols.iter().enumerate() {
                let mut row = 0;
                while row < 7 {
                    if mask & (1 << row) != 0 {
                        let start = row;
                        while row < 7 && mask & (1 << row) != 0 {
                            row += 1;
                        }
                        out.push((
                            cx + col as f32 * px,
                            y + start as f32 * px,
                            px,
                            (row - start) as f32 * px,
                        ));
                    } else {
                        row += 1;
                    }
                }
            }
        }
        cx += 6.0 * px;
    }
    out
}

/// Width in pixels of a string drawn at the given pixel size.
pub fn width(text: &str, px: f32) -> f32 {
    // The chrome is drawn with the proportional page now, so a measurement has
    // to come from the same place the drawing does.
    crate::ui_font::width(text, px)
}
