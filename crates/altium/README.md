# altium (vendored)

A copy of [altiumrs](https://github.com/korbin/altiumrs) at commit
`072290fb2f4cf169632b3baaa2eb2ff798e254b4`, with `crates/altium-derive` beside it.
MIT or Apache-2.0; see the licence files here.

Altidumb uses it to **decode** files. Do not use its writers to save a file a user opened:
they rebuild every record, and lose data doing so (two parameters of `SPI Isolator.SchDoc`,
for example). Save through `altium-io` instead.

Changes from upstream:

- `CompoundFile::class_id`, `sch::Component::from_streams`, `sch::Document::from_streams`, `pcb::Component::from_streams` and
  `pcb::Component::primitive_records` added, and `pcb::writer::v7_layer_id` made public.
- Custom pin text margins are in the same units whether read from a sheet or a library.
- The renderer reports which object it is drawing (`SchItem`, `RenderContext::set_item`), and
  its text layout functions are public.
- `strip_utf8_prefix` no longer panics on damaged files.
- Two-part components get their part letter.
- Schematic drawing follows PDFs that Altium itself exported (published by the projects in
  `corpus/`): sheet entry shapes, pin arrows, pin name margins, title block, zones on A2 and A3
  sheets, differential pair markers, and no hops where wires cross.
- Pins on sheets show their inside and outside symbols.
- `pcb::model3d::model_ids` tells which 3D models there are, without reading them.
- Fonts that are missing, such as Arial on Linux, are replaced by installed ones with the same widths.
- Footprints with empty records of type 16 are read to the end.
- Symbols whose storage name ends in a space are found.
- Pins are hidden if their flags say so, which is the only place where Altium writes it.
- Shapes, pins and texts of a symbol, and everything on a sheet, are drawn in the order of the file, after
  those that can be seen through. What is in the `Additional` stream goes between the rest by its `INDEXINSHEET`.
- Notes are read as text frames, and drawn. Sheet entries point by their I/O type, and harnesses have their pattern.
- Texts of a part show in all its display modes, and stay where they are if they are mirrored.
- `source_index` tells blankets in the `Additional` stream from those in the main one.
- Embedded boards that are linked to their corner are in the right place, and arrays turn as a whole.
- Tests that fail on our sample files are ignored, each with its reason.
