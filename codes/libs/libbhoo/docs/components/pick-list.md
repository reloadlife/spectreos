# Pick list

Status: Available in Rust for the web and native windows; the remaining limits are listed below.

| Field | Decision |
| --- | --- |
| Category | Data and application patterns |
| Kind | Framework-inspired component family |
| Priority | P0 |
| Motion profile | [Selection](../motion.md#motion-profiles) |

## Scope and variants

Rows to select and open, as in a file manager: one is selected, and the app paints what is in them.

Rows can have different heights, titles between them, and controls inside, such as a box to tick. For rows that are each a control, use [`virtual_list_rows`](virtualized-list.md).

## State and interaction contract

The caller owns the data and a `PickListState`, which knows the selected row and how far the list is scrolled.

```rust
let list = PickList {
    label: "Files",
    height: 400.0,
    row_height: 36.0,
    count: files.len(),
    ..PickList::default()
};
let answer = frame.pick_list(1, list, &mut self.list, |frame, row| {
    frame.styled_text(row.bounds, &files[row.index].name, frame.theme().text, TextStyle::default());
});
if let Some(index) = answer.opened { open(index); }
```

- **Pointer:** a click selects, and a second one within half a second opens. A click counts when it ends on the row it began on.
- **Keyboard:** the list is one stop with Tab. Arrow keys, Page Up, Page Down, Home and End move the selection and keep it in view, and Enter opens. Other keys, such as Backspace, are left for the app.
- **Ticking:** Space gives the selected row in `toggled`.
- **Heights and titles:** `tops` says how far down each row begins, and last where the list ends, instead of `row_height`. Rows in `headings` can't be selected, and the keys pass over them.
- **Controls in rows:** what `row` adds with `Frame::control` is clicked instead of the row. Rows come and go as the list scrolls, so give these `tab_stop: false`, and let Space or Enter do the same.
- **On a page:** `margin` leaves room on both sides of the rows, so that the whole page scrolls with the list and the scrollbar is at its edge. With `plain` the app shows by itself which row is selected or under the pointer.
- **From the app:** `select` changes the selection and scrolls to it, and `scroll_to_top` goes back to the start, for new contents.
- **Shorter lists:** when rows disappear, the selection moves to the last row that is left.
- **Scrolling:** with the wheel, a finger, or the scrollbar, which has its own space beside the rows and only shows when it is needed.

## Motion and animation

A finger's throw runs out as in other lists. Selecting, and scrolling to a row, happen at once, so a held arrow key never falls behind.

**Reduced motion:** A throw stops when the finger leaves.

## Accessibility and RTL

The list has its name and is one control. Its rows do not have nodes of their own yet, so a screen reader can't read them. The scrollbar stays on the right.

## Performance and lifecycle

Only rows in view are painted, however many there are. A list at rest draws nothing.

## Acceptance criteria

- A million rows paint no more than fit in view.
- A third quick click doesn't open again, and two clicks on different rows never open.
- The selected row is in view after every key.
- A list that gets shorter is never scrolled past its end.
- A press on a control in a row never selects the row, and the keys still move through the list afterwards.

## Guidelines and visual references

- [Windows list view guidelines](https://learn.microsoft.com/en-us/windows/win32/uxguide/ctrl-list-views)

The code was written for Bhoo. Material Design has no such list, so the look is a Bhoo proposal from its tokens.

## Downloaded reference implementations

No implementation was used.

## References

- [Shared motion design](../motion.md)
- [Catalog](../components.md)

## Browser demonstration

[Open the live Pick list preview](http://127.0.0.1:8766/#/pick-list).

Demonstrates: 100,000 rows with selection, opening by double click or Enter, arrow keys, Page Up, Page Down, Home, End, and a scrollbar.

Remaining scope: Selecting several rows, typing to find a row, rows of different heights, and a node for each row in the accessibility tree.

See [demo coverage and motion baseline](../demo-coverage.md). Natively, the `file_list` example browses real folders, `packing_list` has titles and boxes, and `tools/test-bhoo-desktop.py` uses them with mouse and keyboard on X11 and Windows.
