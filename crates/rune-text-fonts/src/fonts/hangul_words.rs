//! Whether a line may end inside a Hangul word. Unicode's default rules allow it, as they do
//! between Han characters; Korean text also has spaces between its words, and many Korean
//! documents break only there.

use std::cell::Cell;

use super::FontState;
use super::families::bump_global_font_epoch;
use super::measure_scope;

rune_core::tls::thread_local! {
    /// The choice for every window on this thread. Windows and overlays share the main thread.
    static WHOLE: Cell<bool> = const { Cell::new(false) };
}

/// Keeps Hangul words whole at line ends in every window on this thread: with `true`, Hangul
/// breaks where Latin words do, at spaces, and a word wider than its line still breaks if its text
/// wraps anywhere. With `false`, the default, a line may end between any two syllables. Chinese
/// and Japanese text breaks the same either way. Text systems drop what they laid out before
/// their next layout.
pub fn set_whole_hangul_words(whole: bool) {
    if WHOLE.replace(whole) != whole {
        measure_scope::note_line_breaks();
        bump_global_font_epoch();
    }
}

/// Whether Hangul words stay whole at line ends ([`set_whole_hangul_words`]).
#[inline]
pub fn whole_hangul_words() -> bool {
    WHOLE.get()
}

impl FontState {
    /// Whether this text system still holds layouts from before the last
    /// [`set_whole_hangul_words`].
    pub fn hangul_words_behind(&self) -> bool {
        !self.isolated && self.whole_hangul_words != whole_hangul_words()
    }

    /// Takes up [`set_whole_hangul_words`]'s last choice, dropping layouts broken the other way;
    /// true when it changed.
    pub fn follow_hangul_words(&mut self) -> bool {
        if !self.hangul_words_behind() {
            return false;
        }
        self.whole_hangul_words = !self.whole_hangul_words;
        self.drop_shaped();
        true
    }
}
