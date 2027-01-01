# Treemap

Status: Available in Rust for the web and native windows; the remaining limits are listed below.

| Field | Decision |
| --- | --- |
| Category | Data and application patterns |
| Kind | Framework-inspired component family |
| Priority | P1 |
| Motion profile | [Selection](../motion.md#motion-profiles) |

## Scope and variants

Tiles that share an area by their values, such as the folders on a disk.

`Frame::treemap` draws one level. `treemap_layout` gives only the places, for an app that draws its own tiles.

## State and interaction contract

The caller owns the tiles, which one is selected, and what a click does. The widget keeps only which tile the keyboard is on.

```rust
let tiles = [
    TreemapTile { label: "Videos", detail: "212 GB", value: 212.0, ..TreemapTile::default() },
    TreemapTile { label: "Free", detail: "61 GB", value: 61.0, enabled: false, ..TreemapTile::default() },
];
let map = frame.treemap(1, "What fills the disk", 320.0, &tiles, None);
if let Some(index) = map.clicked { open(index); }
```

- **Places:** areas follow the values exactly, in any order, and are as close to squares as they can be. Values that aren't above zero, and tiles far smaller than a pixel, take no space.
- **Pointer:** `pointed` is the tile under the mouse. A click counts when it ends on the tile it began on.
- **Keyboard:** the map is one stop with Tab. Arrow keys go to the closest tile in that direction, Home and End to the biggest and smallest, and Enter or Space clicks.
- **Opening:** where a click only selects, use `opened`. A double click and Enter set it, together with `clicked`.
- **Text:** a name that doesn't fit ends in an ellipsis. The second line is never cut, since half a number would be a wrong one. Tiles that are too small to read have none, so an app should show `pointed` somewhere.
- **Color:** bigger tiles are stronger in the theme's primary color. `colors` sets a tile's own color and the color of its text. `front` gives a tile a darker front below its face, so that it looks like a block; it takes a quarter of the tile at most. Corners are as round as the theme's, and never rounder than 6.

## Motion and animation

A press spreads from the pointer. Pointing and the keyboard's frame appear at once, and new values are shown at once, so a map that is being measured doesn't lag behind.

**Reduced motion:** Nothing spreads on a press; everything else is the same.

## Accessibility and RTL

The map is one list with the name of the tile it is on. Each tile does not have a node of its own yet. Places don't mirror in right-to-left layouts.

## Performance and lifecycle

Places are calculated in each frame. In a release build, a frame with 100 tiles took 0.04 ms to build here, 1,000 tiles 0.09 ms and 5,000 tiles 0.35 ms, without the time to draw it. A map at rest draws nothing. Put the smallest folders together in one tile when there are thousands: nobody can see or hit them.

## Acceptance criteria

- Areas follow the values, tiles don't overlap, and extreme values do no harm.
- A click that begins on one tile and ends on another does nothing.
- Every enabled tile can be reached with the arrow keys from the biggest one in the sample map.

## Guidelines and visual references

- [Squarified Treemaps, by Bruls, Huizing and van Wijk](https://doi.org/10.1007/978-3-7091-6783-0_4)

The code was written for Bhoo from the published algorithm. Material Design has no treemap, so the look is a Bhoo proposal from its tokens.

## Downloaded reference implementations

No implementation was used.

## References

- [Shared motion design](../motion.md)
- [Catalog](../components.md)

## Browser demonstration

[Open the live Treemap preview](http://127.0.0.1:8766/#/treemap).

Demonstrates: A disk's folders by size, with opening, going back, arrow keys and free space that can't be chosen.

Remaining scope: Nested levels in one map, animated changes of level, and a comparison with other toolkits.

See [demo coverage and motion baseline](../demo-coverage.md). Natively, the `desktop_basics` example shows what fills a real folder, and `tools/test-bhoo-desktop.py` clicks in it on X11 and Windows.
