# What we know about Altium's files

There is no official specification. This is what we found out from the sample files, on top of what
the decoder in `crates/altium` knows. **Add to it whenever you learn something**, and say how sure
you are. The code is the final word on details.

Everything here comes from openly licensed files and code. Nothing comes from Altium's software.

## Containers

`.SchDoc`, `.SchLib`, `.PcbDoc`, `.PcbLib` and `.IntLib` are OLE compound files: a small file system
with storages (folders) and streams (files). `.PrjPcb` is INI-style text.

- Some files have empty streams with a "free" start sector. The `cfb` crate fails when such a stream
  grows, so `end_empty_streams` repairs them on opening.
- `.IntLib` holds compressed `.SchLib` and `.PcbLib` files.

## Records

`altium_io::Layout` describes the four ways streams are split:

| Layout | Where | Form |
|---|---|---|
| `Blocks` | schematics, most tables of a board | `u32` length, data. The length's top byte is 1 for binary data |
| `Kinds` | `Rules6` | `u16` kind, then a block |
| `Primitives` | drawn objects of a board | type byte, then as many blocks as the type has |
| `Footprint` | `<name>/Data` in a `.PcbLib` | a block with the name, then `Primitives` |

Text records are `|KEY=value|KEY=value`, ended by a zero byte. In some files the first `|` is
missing. Keys are in capitals or not depending on the version. When changing a field, keep the
order of the others. `Params` does all of this.

**A missing field is not always its default.** Altium leaves out zeros in schematics. In boards, a
missing field usually means that the file is older than the field.

**Texts have one of several encodings, and files don't say which.** Read them with `encoding::decode_utf8_or_1252`, and
write them with `encode_local`:

- A field that Windows-1252 can't hold is there twice, the second time as `%UTF8%KEY` in UTF-8. `Params` keeps both.
- Without that mark, newer versions often write UTF-8 anyway, also where a text has its length before it, as names of pins do.
- Old versions wrote what the machine used. `crates/altium/src/local.rs` tells Chinese (GBK), Cyrillic (Windows-1251) and
  Japanese (Shift JIS) apart by what the letters would be. What could be anything is read as Windows-1252.
- Korean in old files is read as Chinese, because the same bytes mean something in both.

## Schematics

- `/FileHeader` has all records of a sheet. `/Additional` has harnesses and blankets. Harnesses refer only to each
  other. `/Storage` has embedded pictures: always bitmaps
  (BMP) packed with zlib, by the file name in the record that places them. Altium writes the whole path there. We write only the name.
- `RECORD` is the kind: 1 component, 2 pin, 15 sheet symbol, 16 sheet entry, 17 power port, 18 port,
  22 No ERC, 25 net label, 26 bus, 27 wire, 29 junction, 31 sheet settings, 34 designator,
  41 parameter, 43 parameter set, 225 blanket. An off-sheet connector is a power port with
  `IsCrossSheetConnector=T`, and its style is its direction. More are in `sheet/mod.rs` and `symbol/mod.rs`.
- `OWNERINDEX` is the **position** of the owner's record. Children follow their owner directly.
  Everything has absolute coordinates, so moving a part moves all it owns.
- **Drawing order.** Altium draws a sheet strictly in the order of its records, whatever they are: PDFs that it exported
  show so. A filled shape after a text covers it. But shapes with `Transparent=T` come before everything else in their
  part, and the last of those first. What is in `/Additional` goes between the rest by `IndexInSheet`, which
  counts through both streams.
- 209 is a note, with the fields of a text frame, `Author` and `Collapsed`.
- Designators and parameters have no display mode of their own, so they show in each. Whether a text `IsMirrored` changes
  nothing: a text with `Justification=2` ends at its location, mirrored or not.
- Sheet entries point by their `IOType`: 1 is an output and points away from the symbol, 2 an input, 3 both. Only without
  one does `Style` count.
- **Colors of nets** on sheets are in the project: `[NetInfos]` has lines such as `Net5=NetName=GND|NetColor=$001D7638`,
  in hexadecimal as blue, green, red. Nets have the names there that they have in the whole project. Altium draws a band
  50 mil wide behind their wires and bus entries. On boards, a net has `COLOR` as a decimal number, and
  `OVERRIDECOLORFORDRAW` says whether its copper has it too.
- In `/Additional`, 215 is a harness connector, 216 its entries, 217 its type, 218 a harness and 225 a blanket. Owners
  are positions in that stream, marked with `OWNERINDEXADDITIONALLIST=T`, and the first is left out.
- A length is split into whole units of 10 mil and `<KEY>_FRAC`, in 1/100000 of that.
- Fields have a fixed order, listed in `symbol/fields.rs`.
- Pins on sheets are text records. In libraries they are binary, with more about them in streams
  beside `Data`: `PinFrac`, `PinTextData`, `PinSymbolLineWidth` and so on.
- `PINCONGLOMERATE`, a byte in libraries, has the direction of a pin in its low two bits. 4 hides the pin, 8
  shows its name and 16 its number.
- The dots where three or more wire ends meet are junction records too. Altium adds and removes them
  as wires change, and so do we (`Sheet::update_junctions`). Dots that don't follow that rule were
  placed by hand, and are left alone.

## Boards

### Streams

Each kind of object has a storage with `Header` (the count, `u32`) and `Data`.

| Drawn objects (binary) | Tables (text) |
|---|---|
| `Arcs6 Pads6 Vias6 Tracks6 Texts6 Fills6 Regions6 ComponentBodies6` | `Board6 Nets6 Components6 Classes6 Rules6 Polygons6` |
| `ShapeBasedRegions6` and `ShapeBasedComponentBodies6`, twins of two of them | `DifferentialPairs6 Rooms6 SmartUnions UniqueIDPrimitiveInformation` ... |

Lengths are integers of 1/10000 mil. Rules and polygons write them as text, such as `7.874mil`.

### The board's shape

It is in the file twice. The only record of `Board6` has corners like those of a polygon (`KIND0`, `VX0`
and so on), with the first one repeated at the end. `SA` and `EA` always go counterclockwise, whichever
way the outline goes. `BoardRegions` has a region with short lines for arcs, and without a repeated
corner. If something follows the points, it is the same outline with real arcs, 37 bytes a corner as in regions, and
`ISSHAPEBASED` is `TRUE`.

### Regions with their own layer stacks

One sample is a flexible board: `PiMX8MP_BRIDGE_FPC_r0.1.PcbDoc` in `corpus/more/pi-mx8`. No sample has several
regions or split lines (`SPLITLINECOUNT` is 0 in all 41), so we don't change the shape of such boards.

- `LAYERSTACKID` in the record of a region is the `V9_SUBSTACK0_ID` of its layer stack, with a name and `ISFLEX`.
- `BENDINGLINE0` in `Board6` is `angle;radius;fold index;x1;y1;x2;y2;name;?;name of the region`. Lengths are in 1/10000 mil,
  and the eighth value is 0 in the sample. The angle can be negative. The record of the region has the first seven
  values, with positions **from the lower left corner of its outline**, so they change when that corner does.
- `Board6` has the count and the lines **twice**, and all of them have to agree. `Params::set_every` sets such fields.
- With `RIGIDFLEXADVANCED=TRUE`, `USERDEFINEDBOARDREGION0` is the region once more, also twice: text of fields, compressed
  by zlib and in base64. Its corners are those of `Board6` without the repeated one, counted by `MAINCONTOURVERTEXCOUNT`,
  and it says `BENDINGLINECOUNT=0`.

### Drawn objects

Type bytes: 1 arc, 2 pad, 3 via, 4 track, 5 text, 6 fill, 11 region, 12 3D body. All start with
this, a pad in its fifth block and the others in their first:

| Offset | Size | |
|---|---|---|
| 0 | 1 | Layer, in the oldest numbering: 1 top, 2 to 31 inner, 32 bottom, 74 all |
| 1 | 2 | Flags: `0x04` not locked, `0x20` and `0x40` tented, `0x200` keepout |
| 3 | 2 | Net, as a position in `Nets6` |
| 5 | 2 | Polygon it was poured for |
| 7 | 2 | Component |
| 9 | 4 | `0xFFFFFFFF` in every sample |
| 13 | | What the kind needs: positions, sizes and so on. See `footprint/shape.rs` |

`0xFFFF` stands for none. Records of the same kind get longer with newer versions. A new record
copies the ending of an existing one (`Shape::match_version`), so that it fits the file.

- Level and upright tracks have their lower or left end first after they were turned.
- Text is in the record (up to 255 bytes) and in `WideStrings6`, which the record points into. That
  stream has `u32` index, `u32` length in bytes, then UTF-16, for each.
- Every component has a designator and a comment text (flags at bytes 41 and 40 of the record). The
  comment comes first in older files, and second in newer ones.

### Fonts in boards

Boards have the TrueType fonts of their texts in `/EmbeddedFonts6/Data`, one after the other. `/EmbeddedFonts6/Header` is how
many there are, as a `u32`. Each has:

| What | How |
|---|---|
| Full name, family and style, such as `Arial Bold`, `Arial` and `Bold` | Three texts. Each is a `u32` with its length in bytes, then UTF-16 with a zero at the end |
| Bold, italic, and one that is always 1 | A byte each |
| Size of what follows | `u32` |
| The font | A zlib stream with a TrueType file |

**An empty text has the length 2, but nothing follows it.** One sample has that, for the style of Arial Black.

**A font from a collection, such as Cambria Math, has wrong places in its list of tables.** They are those in the collection
(`.ttc`), which isn't there. All are off by the same distance, so `board/fonts.rs` finds the table `head` by its fixed number, and
moves them back.

Footprint libraries have the same in `/Library/EmbeddedFonts`, with the number of fonts in front.

This accounts for every byte of the 103 fonts in 48 samples. We draw, check and plot with them, and write them back as they are.
If a font is neither in the file nor on the computer, Messages says so when the board opens, and so does the list before ordering.
The fonts belong to their makers: never commit one, and use it only for the file that has it.

### Keepouts

Tracks, arcs, fills and regions with the flag `0x200` keep something out: of their layer, or of all if
they are on the Keep-Out Layer (56). They aren't copper. Newer records say what in the four bytes after
the layer's newer id (45 in tracks, 56 in arcs, 46 in fills), and regions in `KEEPOUTRESTRICTIONS`: 1 vias,
2 tracks, 4 copper, 8 pads on one side, 16 pads through the board. 31 is everything,
and 0 nothing: Altium pours over the one such fill, in `DD2090_4CAM_FFC.PcbDoc`. The samples have 4, 11, 24, 27 and 31,
so which of the other bits is which is from the order in Altium's dialog. Files with tracks of 45 bytes have arcs
of 56 and fills of 46, without these four bytes; newer ones have 49, 60 and 50.

Regions on the Keep-Out Layer without the flag are in three boards that Altium checked. It found nothing wrong with
the fiducials inside them, so the rule check here leaves such regions out as well.

### Dimensions

`Dimensions6` has text records behind a number of two bytes, which is `DIMENSIONKIND`: 1 linear, 6 baseline. Their lines and
arrows are nowhere in the file, so they have to be worked out:

- `REFERENCE0PRIM` is the position of what is measured, `REFERENCE0OBJECTSTRING` its kind, and `REFERENCE0POINTX` the point.
  **These positions change when other objects go.** With -1 and `NoObject`, only the point counts.
- `X1`, `Y1` is on the line with the arrows, and `ANGLE` its direction, where half a turn makes no difference.
- Extension lines begin 10 mil from a track's edge, a pad's opening in the solder mask, or its hole if that is larger. They
  begin right at a point that belongs to nothing.
- Arrows are a third as high as they are long. They point inward from outside if the ends are closer than two arrows.
- `TEXT1X`, `TEXT1Y` is where the text begins. `TEXTFORMAT` is an example: `10` is only the number, `10 (mil)` has the units.
- `LX`, `LY`, `HX`, `HY` is the box around all of it, which `board/dimensions.rs` compares ours with.

### Rooms and classes

A room is a rule in `Rules6` of the kind `RoomDefinition` (22 in front, 45 in the list of guids), with an
outline like that of a polygon. Its components are those in its first scope, usually a class with the
same name. `CONFINEMENTSTYLE` is `ConfineIn` or `ConfineOut`.

`Classes6` has classes of nets, components and so on, with members `M0`, `M1` by name. `SUPERCLASS=TRUE` is
for those that Altium keeps itself, such as all nets. Rules name classes in their scopes, so these have
to change along with a class's name.

### Teardrops

A teardrop is a region of the track's net with the flag `0x10`. `USB2CAN.PcbDoc` has 201, and
`board/teardrops.rs` says what they show about their shape. Nothing links it to its pad, so when something changes, `board/teardrops.rs` looks at what each one
touches. Newer files keep the sizes in `Board6`, in percent: `TEARDROPPARAM_PERCENTFORVIAS_LENGTH`, and
so on for `PADS`, `TRACKS` and `TJUNCTIONS`. `TEARDROPPARAM_FLAGSEX` is the other settings, and which bit
is which isn't known, so it stays as it is.

### Layers that belong together

A component that goes to the other side takes its mechanical layers along if they are a pair. The pairs
are in the kinds of the layers in `Board6`: `V9_CACHE_LAYER70_MECHKIND=AssemblyTop` goes with the one that
is `AssemblyBottom`. Older files don't have kinds, and their mechanical layers stay as they are.

### Positions are the only identity

These all name a record by its kind and position, and have to follow when others are added or
removed: net, polygon and component links, `UniqueIDPrimitiveInformation`,
`ExtendedPrimitiveInformation`, `PrimitiveGuids`, `PrimitiveParameters`, the streams with stored
violations, `WaivedViolations`, and `PADINDEX` in regions. `Board::follow` and `pcb/lists.rs` handle them, and
`check_lists` in `tests/common` checks them after every edit.

- **`PrimitiveGuids`** (newer files) has 24 bytes for each record, in no order: `u32` kind, `u32`
  position, guid. Every record of these has exactly one: 1 to 6 as the types above, 8 nets,
  9 components, 10 polygons. Rules have the number of their kind plus 23, up to `NetAntennae` (79).
  After that, 91 and 92 are the assembly testpoints, 99 silk to board region, 104 modified polygon and
  106 board outline clearance. What 22, 83, 84, 89, 90 and others are is unknown.
- **`PrimitiveParameters`** has groups for components: a record with the component's `UNIQUEID` as
  `PRIMITIVEID`, in newer files its position as `ID=Component#3`, and `COUNT` records after it. The
  header counts groups.
- **Violations** (`TClearanceViolation` and so on, names cut to 31 letters) have `PRIM1ID`,
  `PRIM1INDEX`, `PRIM2ID`, `PRIM2INDEX`, and `RULEINDEX`, the position in `Rules6`.
- `WaivedViolations` has the violations that someone accepted: `RULEINDEX`, `PRIM1KIND`, `PRIM1INDEX` and
  the same for the second, with who, when and why. `Board` is the board itself, and `PolyRegion` is a
  record in `Regions6`. Altium keeps them in the lists above as well. We don't report them.

### Regions and bodies

Text fields start at byte 18, after their length. Then comes the outline: a count, and pairs of
`f64`. Holes follow in the same form. Their number is at byte 14. `KIND` is 0 for copper, 1 for a
polygon cutout (`MAX5719 Breakout.PcbDoc` has real ones). The twin in `ShapeBased...` has an outline with real arcs, 37 bytes a corner, and
repeats the first corner at the end. `V7_LAYER` is `TOP` or `BOTTOM`, not `TOPLAYER`.

A hole in the board is a region as well: `LAYER` is `KEEPOUT` (56 in the first byte), `V7_LAYER` is
`MULTILAYER`, and `KEEPOUT` and `ISBOARDCUTOUT` are `TRUE`. All of 189 in 55 boards by Altium have the same
fields in the same order. `ISSHAPEBASED` is `TRUE` for those that were made from arcs. The border of the board
is only in `Board6` and `BoardRegions`, and says nothing of its holes. `BoardRegions` has one region that says
`ISBOARDCUTOUT=TRUE` too, which is the board itself.

A panel has other boards in `EmbeddedBoards6`: text records with `DOCUMENTPATH`, `ROWCOUNT`, `COLCOUNT`,
`ROWSPACING`, `COLSPACING` (from one board to the next) and `ROTATION`. `X` and `Y` are where the origin of the
first board goes if `ORIGINMODE` is 0, and else its lower left corner. The whole array turns around that place.
`X1` to `Y2` are its bounds before it is turned. Nobody has seen a record with `MIRROR=TRUE` yet.

### Turning and flipping

- **To the other side:** mirror x, swap paired layers, and negate the rotation. Mechanical layers are pairs by
  `MECHPAIR0L1` and `MECHPAIR0L2` and so on, whose last value has a line end behind it, or by their `MECHKIND`.
- Models of 3D bodies (`MODEL.MODELTYPE` 1) are turned around X, Y and then Z by `MODEL.3D.ROTX` and so on,
  and raised by `MODEL.3D.DZ`. On the bottom side they are then turned over around X. Last come
  `MODEL.2D.ROTATION` and the place, `MODEL.2D.X` and `Y`. `Models/Data` has their ids, in the order of
  the streams `Models/0`, `Models/1` and so on, which are STEP files, compressed with zlib.
- The outline of a body with a model is the box around the model as it stands there. `STANDOFFHEIGHT` is the
  model's lowest point and `OVERALLHEIGHT` its highest. That holds for all 96 models in the sample libraries that
  we can read. `CHECKSUM` is the sum of all bytes of the STEP file, each times
  its position, counted from 0, plus the first byte once more, modulo 2^32. In `Models/Data` it has a sign, and in
  bodies (`MODEL.CHECKSUM`) it hasn't. That is so for 139 of 140 models in the samples, and the other one has 0.
- 3D bodies: only `MODEL.3D.ROTZ` (if `MODEL.MODELTYPE` is 1) and `TEXTUREROTATION` change.
  `MODEL.2D.ROTATION` stays. `BODYPROJECTION` changes with the side.

### Nets, classes and rules

- Violations are in storages such as `TClearanceViolation`, with both objects, their distance and the
  nearest points. Names of storages are cut off after 31 characters, so look for
  `TSilkToSolderMaskClearanceViola`.
- The rule `ComponentClearance` has `VERTICALGAP=100000mil` for infinite, and negative values to turn it
  off for some components.
- Openings in the solder mask of rectangular pads have sharp corners. Texts on the silkscreen are
  measured by their strokes, not by a box.
- The layer stack is in `Board6`, up to four times. All of them have to agree:
  1. A chain by old numbers: `LAYER1NEXT=2`, `LAYER2PREV=1`. Each copper layer has the dielectric below
     it (`DIELTYPE` 0 not said, 1 core, 2 prepreg, 3 mask).
  2. `LAYER_V8_0NAME` and so on: the stack from the top, then drawing layers. Dielectrics are entries of
     their own, with ids from `0x01040001`. Signals are `0x0100nnnn`, planes `0x0101nnnn`.
  3. `V9_STACK_LAYER0_NAME`, the same without drawing layers, and `V9_CACHE_LAYER0_NAME` with every layer
     there can be. What is in the stack has fields such as `{id of the part}CONTEXT` there. Dielectrics
     that were removed stay in the cache.
  4. `V9_STACKCUSTOMDATA` in newer files: XML, compressed with zlib and written as base64. Its layers have
     the same ids. Paste isn't in it. Via spans and impedance profiles refer to layers.

  `LAYERSET1LAYERS` lists inner layers by name. No other stream changes when layers are added.
- The record of `Board6` has lines: every so often a value ends with a carriage return, before
  `|RECORD=Board`. Keep it when such a value changes.
- `DifferentialPairs6` has a record with `NAME`, `POSITIVENETNAME` and `NEGATIVENETNAME` for each pair. The
  widths of their tracks are checked by the rule `DiffPairsRouting`, with `TOPLAYER_MAXWIDTH` and so on,
  instead of the rule `Width`.
- The rule `MatchedLengths` compares times if `USEDELAYUNITS` is set, with `DELAYTOLERANCE` in ps, and
  otherwise lengths, with `TOLERANCE`. `CHECKNETSINDIFFPAIR`, `CHECKDIFFPAIRVSDIFFPAIR` and `CHECKOTHERS`
  say what is compared. The time for each meter of a layer is `TP` of its `TransmissionLine` in
  `V9_STACKCUSTOMDATA`. The one stored violation we have fits this to 0.006 of 335 ps.
- `Design Rule Checker Options6`: `ONLINERULESETTOCHECK` and `RULESETTOCHECK` list the kinds of rule
  that are checked while editing and on demand, by the number in front of the rules' records.
- `Nets6`: `LOOPREMOVAL=FALSE` keeps old tracks when a connection of the net is routed again. All
  samples say `TRUE`.
- `Classes6`: `KIND` 0 for nets, 1 for components. Members are `M0`, `M1` and so on.
- Rules have a `PRIORITY`, with 1 first, and two scope expressions. The first rule of its kind that
  fits, either way around, decides.
- The two bytes in front of a rule are the number of its kind. AltiumSharp's authors found that Altium
  **crashes** if they belong to another kind. `pcb/rule.rs` has all numbers we know.
- `Width` rules repeat their widths for each layer (`TOPLAYER_MINWIDTH`, `MIDLAYER1_PREFWIDTH`), and
  those win.
- `NETSCOPE` limits a rule to objects of `DifferentNets`, `SameNetOnly`, `DifferentPairs` or `AnyNet`. When
  Altium pours, it keeps the distance of rules for `DifferentPairs` from everything, though it isn't a
  violation to be closer. All pours of `EL6905.PcbDoc` show it. See `Check::pour_clearance`.
- Newer `PolygonConnect` rules may have fields for each kind of object, `THPAD.CONNECTSTYLE`,
  `SMDPAD.CONNECTSTYLE` and `VIA.CONNECTSTYLE`, instead of `CONNECTSTYLE`. `PlaneConnect` has `PAD.` and
  `VIA.`. Read them with `Rule::text_of` and `Rule::length_of`.
- Classes in `Classes6` have a `KIND`: 0 nets, 1 components, 2 from-tos, 3 pads (`U1-3`), 4 layers, 5
  design channels, 6 differential pairs, 7 polygons.
- `Clearance` rules have `GAP`, and may have `OBJECTCLEARANCES` for pairs of kinds:
  `ClearanceObj_Arc-ClearanceObj_THPad:78740`, in 1/10000 mil. Kinds include `Track`, `Arc`,
  `SMDPad`, `THPad`, `Via`, `Fill`, `Poly`, `Region`, `Text` and `Hole`.
- Without `IGNOREPADTOPADCLEARANCEINFOOTPRINT`, as in older files, pads of one component don't
  violate clearances with each other.

`DiffPairsRouting` has the gaps in `MINLIMIT`, `MAXLIMIT` and `MOSTFREQGAP`, and can have others for a layer, such as
`TOPLAYER_MAXGAP` and `TOPLAYER_PREFGAP`, which count instead. `MAXUNCOUPLEDLENGTH` limits how far the nets go without each other.
Altium's documentation doesn't say what that means. Its reports do: "Differential Pairs Uncoupled Length using the Gap Constraints",
with one violation for a pair. So we count what has no track of the other net within the largest gap. Two samples whose
reports are public have no such violation there, and none here.

### Internal planes

Three boards from Luxonis have them (`corpus/oak`). What we store looks like theirs, and our plots cover
the same area as Altium's to 0.0002 %.

- Nothing in the file is the copper itself. It is everything up to `PLANE1PULLBACK` from the edge, less
  what is drawn on the layer (39 to 54), which is a gap. Holes get room by the rules `PlaneClearance` and
  `PlaneConnect`, both measured from the hole. Spokes are at 45 degrees.
- The edge is there as tracks and arcs, twice as wide as the pullback, along the edge of the board. Their
  polygon link is `0xFFFE`, and they have no net. `pcb/planes.rs` makes them again if the board's shape,
  the stack or the pullback changes.
- `PLANE1NETNAME` in `Board6` is the net of a plane, `(No Net)`, or `(Multiple Nets)` if it is split.
- Each part of a plane has a record in `Polygons6` with `POLYGONTYPE=Split Plane`, `LAYER=PLANE1`, its
  outline and its net, also if there is only one. These records must never be poured.
- In `V9_STACKCUSTOMDATA`, a plane has the type `f59fab94-c5ed-467d-94cd-f60a323c5d5b` and a property
  `PullbackDistance`. Copper may have a `Weight`, in `oz` or `g`.
- Altium plots planes as negatives (`.GP1`, with `TF.FilePolarity,Negative`). We plot them as positives,
  like all other copper, and say so in the same attribute.

### Polygons

A record in `Polygons6` has the settings and the outline (`KIND0`, `VX0`, `VY0`, and for arcs `CX0`,
`CY0`, `SA0`, `EA0`, `R0`). The copper is regions that name the polygon and have no net of their own.

| Field | |
|---|---|
| `NAME` | Numbers of the letters: `71,78,68` is `GND` |
| `POURINDEX` | Lowest is poured first, and the others make way for it |
| `POUROVERSTYLE` | 0 nothing, 1 everything of the net, 2 only polygons of the net. `POUROVER` is true for 1 |
| `AREATHRESHOLD` | Smallest island, in square units: divide by 1e8 for square mils |
| `NECKWIDTHTHRESHOLD`, `ARCRESOLUTION` | Narrowest copper, and how exact curves are |

`SHELVED=TRUE` puts a polygon away. Altium can leave its copper in the file, so we ignore that, and take it out when
we shelve one. What `RESTORELAYER` and `RESTORENET` are
for isn't known, so they stay as they are. `HATCHSTYLE` is `Solid` in all samples. The other names,
`90Degree`, `45Degree`, `Horizontal`, `Vertical` and `None`, are from the vendored decoder. A hatched
polygon has tracks that name it, as wide as `TRACKWIDTH` and `GRIDSIZE` apart. Its edge is the middle of
the outer tracks, as the documentation says.

How Altium pours, worked out by comparing with its results (98.4% to 100% the same area):

1. Cut everything of other nets out of the outline, grown by its clearance. Pads of the same net are
   cut out too, grown by the air gap, if they get a relief.
2. Remove what is narrower than the neck width.
3. Remove small islands.
4. Lay the spokes over it, but only those that end on copper. They may cross the gaps of other pads
   of the net.
5. Remove islands that touch nothing of the net, if asked to.

Curves come out about 0.35 mil further away than the clearance. We are closer to it.

## Projects

- `[Design] HierarchyMode`: 0 automatic, 1 flat, 2 hierarchical, 3 global, 4 strict hierarchical.
- `[Electrical Rules Check]`: `Type1` and so on follow the order of Altium's list of violations.
  Levels are 0 no report, 1 warning, 2 error, 3 fatal error.
- `[ERC Connection Matrix]`: 17 rows of letters, one for each kind of pin, port and sheet entry. The
  dialog has the kinds in order (`ProjectOptionsDialog.tsx`), and the letters begin the names of the
  levels.
- Files have either kind of line end. They are UTF-8 if they begin with a mark, and otherwise mostly in
  the old Windows encoding.
- `[Annotate] SortOrder`: 3 is across, then down.
- `[ProjectVariant1]` and so on are variants. `Description` is the name. Each `Variation` is about one part,
  by designator and by the same ids that boards have. `Kind` is 0 for fitted, 1 for not fitted and 2 for an
  alternate part: `tests/variants.rs` compares that with a list that Altium made. Parts that aren't
  named are fitted. `ParamVariation5` is a value, and `ParamDesignator5` says of which part.

Each file of a project has a section, `[Document1]` and so on, without gaps in the numbers. `DocumentPath` is
written from the folder of the project, with backslashes. `project_files.rs` adds and removes these sections.

## Finding out more

The best tool is comparison. Find two records in the samples that differ in only one way, or the
same footprint placed twice, and look at which bytes differ. `pcb/compare.rs` does this for whole
components, and `tests/pour.rs` for copper. Then write a test, so that it stays true.

## Draftsman documents

`.PCBDwf` files aren't compound files. Six samples are in `corpus/more/draftsman`. We found this out from them and from
over 300 others that people have published, and from nowhere else. `altium-io/src/drawing.rs` reads and writes the blocks, and `engine/src/draftsman` the contents.

- **Blocks.** A file is a row of blocks. Each begins with three numbers: flags, the length when unpacked (1 MiB, but for the
  last block), and the packed length, which is only there if bit 0 of the flags is set. Numbers have 7 bits in each byte, the
  lowest first, and a set top bit says that more follows. Packed data is a plain LZ4 block.
- **Contents.** Unpacked, it is one XML text in UTF-8, as .NET's `DataContract` writes it: a `Document` whose elements are in
  a fixed order, with `i:type` for the kind of an item and `i:nil` for nothing.
- `Pages/Page/Items/Item` is what is on a sheet: `Text`, `Line`, `Rectangle`, `Picture`, `Note`, `Callout`, `LinearDimension`,
  and views such as `BoardAssemblyViewData`, `BoardFabricationViewData`, `DrillViewView`, `DrillTableBoardView`,
  `LayerStackLegendView` and `BillOfMaterialsView`. What came from a template has `OriginatedFromTemplate`.
- Lengths are in 1/96 inch, and Y goes up from the lower left corner of the sheet. Positions on the board are from its origin.
  `UseDocumentFont` means all of the document's font, also its size. Styles for fonts, lines, fills and arrows are in lists of the document, and items name them by `Id`.
- The document has its own copy of what it shows of the board (`BoardAssemblyInformation`, `BoardLayersGeometryInformation`,
  `DrillTableInformation`, `LayerStackInformation`, `BillOfMaterialsInformation`). *Import Changes* replaces it.
- **Anchors.** Dimensions hold on to a view by the words in `SnapId`, such as `GI|Board Outline|Line: 0, 0, 225.6, 0`: what it is, and
  where on the board. `PointOnPage` is where the point was when the file was written.
- **Most choices are there twice,** as a name and as a number in a field that ends in `V2`. We only know the names that the samples
  have. Never guess one: a name that Altium doesn't know could make the file unreadable there. Leave out a number you don't know.
- **Views with parts** (`BoardAssemblyViewData`). `ViewComponentDisplaySettingsData` says which copper (`ShowTopology`), pads, solder
  mask (`ShowMaska`) and paste (`ShowPasta`) are shown, each with its color. `A` is how much a color covers. The mask is drawn where it
  is, so its layer's shapes are left out. `ShowedLayers` has the mechanical layers. The first is in front.
- `SilkScreenDisplayMode` is `None`, `WithComponents`, or something else for silkscreen that belongs to no part. No sample has
  that one, so we read it but don't write it. `InComponent` in the layer's shapes tells which belong to a part.
- `NonFittedComponentDisplayMode` is `MeshBox` in the samples. We take `Hide` and `Cross` from the words in Altium's documentation.
- **Patterns.** The lines of a `FillStyle` repeat every (`HatchSpacingScale` + `HatchLineThickness`) × 4/3 units, measured along the edge
  of the paper. This comes from Altium's PDF files of both samples.
- **Views from the side** are unfolded around the view from the top: with a rotation of 0, the top of the board is on the left in the
  view from the right, and below in the one from the back. Parts that aren't fitted aren't drawn in them.
- **Dimensions.** `DimensionReferencePoint` is the middle of the text. It is counted on the paper, not in the scale of the view, from
  the left or lower end. 0.9.0 took it for a position on the board, so its drawings have their dimension lines elsewhere.
- **Tables.** A row is as high as its text (1.2 × the font size for each line) and one thickness of the lines. The same goes for widths.
  Rows with a drill symbol are 8 higher than the symbol. Symbol 0 is a circle, 1 a triangle that points down, 9 a square.
- **Notes.** The title stands on `StartPoint`. Below it, each number has a column 18 wide, with `HorizontalSpacing` on both sides, and no
  item is lower than 18.
- A `Text` with `ClipToBounds` leaves out the lines that don't fit as a whole.
- Altium only stores the shapes of layers that a view shows. To show another one, turn it on and use *Import Changes*.
- Elements have to be in Altium's order. `what_is_written_about_a_board_has_the_same_structure_as_altiums` compares ours with the
  samples.
- **Parts from the side.** `AssemblyDrawingsFront`, `…Right`, `…Back` and `…Left` have the outline of a part's body and the lines in it.
  X is from the middle of the part. All four are as seen through the board from the front or from the right, so the back isn't
  mirrored. Heights start at the side of the board that the part is on. For parts on the bottom they go below zero.
- **Room in views from the side.** `Height` of a kind of part is from its lowest point (`MinZ`) to its highest. `BoardBoundsBack` and
  `BoardBoundsRight` have room for the largest `Height` both above and below the board, in all 254 samples that have them. Views are
  placed by these bounds.
- **Isometric views** (`BoardProjectionViewData`) show lines that are stored in `BoardProjectionInformation/ProjectionData`, for `ISOTop`,
  `ISOBottom`, `ISOFront` and `ISOBack`. With X and Y as on the board, Z up and the top of the board at 0, a point is at:

  | View | Across | Up |
  |---|---|---|
  | `ISOTop` | √½ (x − z) | √⅙ (2y − x − z) |
  | `ISOBottom` | √½ (x + z) | √⅙ (z − x − 2y) |
  | `ISOFront` | √½ (x + y) | √⅙ (y − x + 2z) |
  | `ISOBack` | √½ (x − y) | √⅙ (−x − y − 2z) |

- **Realistic views** have a PNG, either in the view or for each side in `RealisticBitmaps`. We keep them, and make none: without
  one, we draw the layers in color.
- **What a dimension measures.** Round dimensions hold on to an arc by its middle, radius and angles. Angular ones say in which of the
  four sectors between two lines they are. Older files have the turn of a view only by name, such as `Ccw90`.
- **Older files** have a body as several outlines at different heights instead of lines. Each covers those before it. Their bill of
  materials is a list of sorted rows.
- **Not known:** section views and the views of counterholes. None of the samples has one, so we don't know their names.
- `BoardSourceName` and `SourceDocumentName` can have the whole path on the author's computer.
