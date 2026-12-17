use notezero::core::bookmarks::{
    copy_bookmarked_lines, cut_bookmarked_lines, delete_bookmarked_lines,
    delete_unbookmarked_lines, BookmarkSet,
};

#[test]
fn toggle_next_prev_and_wrap_around() {
    let mut bm = BookmarkSet::default();
    assert!(bm.is_empty());
    assert_eq!(bm.next_after(0), None);
    assert_eq!(bm.prev_before(0), None);

    assert!(bm.toggle(2));
    assert!(bm.toggle(7));
    assert!(bm.toggle(12));
    assert_eq!(bm.len(), 3);

    // Forward wrap-around
    assert_eq!(bm.next_after(0), Some(2));
    assert_eq!(bm.next_after(2), Some(7));
    assert_eq!(bm.next_after(7), Some(12));
    assert_eq!(bm.next_after(12), Some(2));

    // Backward wrap-around
    assert_eq!(bm.prev_before(12), Some(7));
    assert_eq!(bm.prev_before(7), Some(2));
    assert_eq!(bm.prev_before(2), Some(12));

    // Toggle off
    assert!(!bm.toggle(7));
    assert_eq!(bm.lines(), vec![2, 12]);
}

#[test]
fn invert_and_shift_on_line_insert_delete() {
    let mut bm = BookmarkSet::default();
    bm.toggle(1);
    bm.toggle(3);
    bm.invert(5);
    assert_eq!(bm.lines(), vec![0, 2, 4]);

    // Inserting 2 lines at col 0 of line 2 shifts >= 2 by +2
    bm.adjust_for_line_delta(2, 0, 2);
    assert_eq!(bm.lines(), vec![0, 4, 6]);

    // Inserting 1 line mid-line at line 4 shifts only > 4
    bm.adjust_for_line_delta(4, 3, 1);
    assert_eq!(bm.lines(), vec![0, 4, 7]);

    // Deleting 2 lines starting at line 3 removes line 4 and shifts 7 -> 5
    bm.adjust_for_line_delta(3, 0, -2);
    assert_eq!(bm.lines(), vec![0, 5]);
}

#[test]
fn copy_cut_delete_and_delete_unbookmarked_lines() {
    let text = "line0\nline1\nline2\nline3\nline4";
    let mut bm = BookmarkSet::default();
    bm.toggle(1);
    bm.toggle(3);

    assert_eq!(copy_bookmarked_lines(text, &bm), "line1\nline3");

    let mut bm_cut = bm.clone();
    let (cut, remaining) = cut_bookmarked_lines(text, &mut bm_cut);
    assert_eq!(cut, "line1\nline3");
    assert_eq!(remaining, "line0\nline2\nline4");
    assert!(bm_cut.is_empty());

    let mut bm_del = bm.clone();
    assert_eq!(
        delete_bookmarked_lines(text, &mut bm_del),
        "line0\nline2\nline4"
    );
    assert!(bm_del.is_empty());

    let mut bm_inv = bm.clone();
    assert_eq!(delete_unbookmarked_lines(text, &mut bm_inv), "line1\nline3");
    assert_eq!(bm_inv.lines(), vec![0, 1]);
}
