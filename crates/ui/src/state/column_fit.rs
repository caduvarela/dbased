//! The pure half of fitting a grid column to its content (docs/PROJECT.md 6.3). The grid
//! measures text with GPUI; what to measure and how to clamp the result lives here.

/// Content width never goes below this, so an empty or one-character column stays grabbable.
pub const MIN_CONTENT_WIDTH: f32 = 40.0;
/// Content width never goes above this: one huge text value must not push every other
/// column off screen. The cell padding comes on top of it.
pub const MAX_CONTENT_WIDTH: f32 = 600.0;
/// Cells measured per fit. Measuring every loaded row (up to 4,800) would stall the
/// double-click; the widest text is almost always among the longest strings.
pub const MEASURED_CELLS: usize = 64;

/// The longest `limit` texts by character count, longest first.
pub fn longest_texts<'text>(
    texts: impl Iterator<Item = &'text str>,
    limit: usize,
) -> Vec<&'text str> {
    let mut sorted: Vec<&str> = texts.collect();
    sorted.sort_by_key(|text| std::cmp::Reverse(text.chars().count()));
    sorted.truncate(limit);
    sorted
}

/// The content width that shows the header and the widest measured cell whole, within bounds.
pub fn fit_content_width(header_width: f32, cell_widths: impl IntoIterator<Item = f32>) -> f32 {
    let widest = cell_widths.into_iter().fold(header_width, f32::max);
    widest.clamp(MIN_CONTENT_WIDTH, MAX_CONTENT_WIDTH)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widest_of_header_and_cells_wins() {
        assert_eq!(fit_content_width(90.0, [50.0, 120.0, 80.0]), 120.0);
        assert_eq!(fit_content_width(150.0, [50.0, 120.0]), 150.0);
    }

    #[test]
    fn no_cells_fits_the_header() {
        assert_eq!(fit_content_width(90.0, []), 90.0);
    }

    #[test]
    fn width_is_clamped_to_the_bounds() {
        assert_eq!(fit_content_width(5.0, [8.0]), MIN_CONTENT_WIDTH);
        assert_eq!(fit_content_width(10.0, [5000.0]), MAX_CONTENT_WIDTH);
    }

    #[test]
    fn longest_texts_are_picked_longest_first() {
        let texts = ["a", "abcd", "ab", "abc", "héllo"];
        assert_eq!(longest_texts(texts.into_iter(), 2), ["héllo", "abcd"]);
        assert_eq!(longest_texts(texts.into_iter(), 0), Vec::<&str>::new());
        assert_eq!(longest_texts([].into_iter(), 3), Vec::<&str>::new());
    }
}
