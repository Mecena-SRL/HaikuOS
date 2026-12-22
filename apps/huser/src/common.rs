//! `comctl32`: i controlli più ricchi.

w! {
    fn InitCommonControls() {}
    fn InitCommonControlsEx(_p: *const u8) -> i32 { 1 }
}
