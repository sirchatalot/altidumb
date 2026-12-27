# altium (vendored)

A copy of [altiumrs](https://github.com/korbin/altiumrs) at commit
`072290fb2f4cf169632b3baaa2eb2ff798e254b4`, with `crates/altium-derive` beside it.
MIT or Apache-2.0; see the licence files here.

Altidumb uses it to **decode** files. Do not use its writers to save a file a user opened:
they rebuild every record, and lose data doing so (two parameters of `SPI Isolator.SchDoc`,
for example). Save through `altium-io` instead.

Changes from upstream:

- `CompoundFile::class_id` added.
- `strip_utf8_prefix` no longer panics on damaged files.
- Tests that fail on our sample files are ignored, each with its reason.
