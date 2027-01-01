# mStream Terminal UI Kit

The design standard for every ratatui surface in this project — the setup
wizard first, any screen after. Every value here is ratatui-renderable:
named ANSI colors, `BorderType::Rounded`, cell/row spacing, text glyphs.
The visual companion (the same standard, drawn) lives on the design
canvas: <https://claude.ai/code/artifact/8eb74e0a-b721-434c-9ff7-b6f02385aab8>.
The shipped implementation is `src/kit/`: `Surface<A>` (the per-frame
click/tip/scrollbar registries plus pointer, tooltip dwell, capture and
hold-repeat, generic over each screen's action enum), the widgets as
free functions (`tall_button` and `tall_secondary` over one
`tall_frame`, `tall_frame_bordered` for the thick border, `button`,
`cursor_ring`, `modal_frame(_anchored)`,
`modal_close`, `scroll_list` and `scroll_items`, `letter_strip`, `draw_tooltip`,
`input_display`), the pure geometry (`table_view` and the `ListView`
that carries a list's offset, its reveal flag and whether the keyboard
holds its cursor across frames, `letter_index`,
`wrap_words`, `bar_jump`, `tooltip_rect`, `caret_cell`), the hover test
(`Surface::hovers`), the pointer contract, and `kit::theme` (the fixed
palette + the OSC 11
ground lease). `src/setup/` is the reference consumer — a new screen
embeds a `Surface`, draws kit widgets, and wires its event loop to the
surface's `hit`/`arm_bars`/`motion`/`drag_action`/`hold_action`/
`dwell_tick` in a dozen lines. When this document and that code
disagree, fix one of them in the same change.

## Palette

Two regimes, deliberately different:

- **The setup wizard ships FIXED colors.** It is the brand moment, so it
  looks the same in every terminal that can carry it. `src/kit/theme.rs`
  resolves the table below once at startup through a three-tier ladder:
  **truecolor** (`COLORTERM` contains `truecolor`/`24bit` — macOS 26's
  Terminal.app advertises this) → **256-color** (`TERM` contains
  `256color`; cube/ramp indexes 16+ only — the first 16 are repainted by
  terminal themes; older Apple Terminals land here) → **named ANSI** (the
  floor: the adaptive palette, no ground painting — a 16-color console
  keeps its own background).
  `MSTREAM_SETUP_THEME=ansi|256|truecolor` overrides detection.
- **The player inherits the terminal theme.** Named ANSI only — never
  `Color::Rgb`, never `Color::Indexed` — so the user's own theme paints
  the app. Any future fixed-scheme surface opts in the wizard's way:
  module-local, through its own resolved theme, never by changing the
  player's `ui::Theme`.

| Token | Role | Truecolor | 256 | Named floor |
|---|---|---|---|---|
| TEXT | body text, values, paths | `#d8dee9` | 253 | default fg |
| GROUND | the painted background (fixed tiers only) | `#12131c` | 233 | terminal's own |
| ACCENT | actions, name chips, focus borders, selection bg | `#7aabdf` | 110 | `LightBlue` |
| BRIGHT | hover states, the active rename chip and caret | `#8fd6e8` | 117 | `Cyan` |
| DIM | hints, labels, idle borders, text buttons, table headers | `#7a82a0` | 60 | `DarkGray` |
| GOLD | the bottom rule, warnings/errors, the warning modal | `#e5c07b` | 179 | `Yellow` |
| OK | checked boxes, progress, success | `#98c379` | 114 | `Green` |
| DANGER | destructive hover (the row [X]), and Remove in a seed row's menu at rest (auto-dj clause 64); never decoration | `#e06c75` | 167 | `Red` |
| ON-ACCENT | fg on accent-filled cells (selection rows) | `#0d1017` | 232 | `Black` |

Element specs below name colors by floor name (LightBlue = ACCENT,
Cyan = BRIGHT, DarkGray = DIM, Yellow = GOLD, Green = OK, Red = DANGER,
Black = ON-ACCENT) — this table is the mapping; code goes through the
tokens.

Rules:
- Emphasis is `Modifier::BOLD`, and only BOLD. Dim text is fg DarkGray,
  not `Modifier::DIM` (uneven terminal support).
- Selection bg is ACCENT with ON-ACCENT fg. **Hover never uses the
  selection bg — hover brightens** (DIM→BRIGHT, ACCENT→BRIGHT). (One logged
  exception: the hand on a toggle chip is a slab in the chip's own state,
  OK or DIM — Toggle chips, below.)
- **In the desktop window DANGER is the pointer's alone** (2026-12-09,
  the owner's ruling 5 of 2026-12-01): the Studio kit's `danger_ink`
  gives a word or a mark that destroys its red only under the pointer,
  its own ink at rest — the queue's cross, the track sheet's Remove from
  queue. Where the cells set it at rest (the sheet's Remove from queue, a
  seed row's Remove) they keep it, the window's `MSTREAM_WINDOW_CELLS=1`
  and the cells modals still on the scrim among them, until each has its
  egui face.
- Cards and panels have **no background fill** — the ground is the only
  background (the wizard's painted GROUND on fixed tiers, the terminal's
  own on the floor).
- **The GROUND is all-or-nothing, gated on OSC 11 ownership.** Terminals
  reserve margin pixels around the cell grid painted with their DEFAULT
  background — cell fills can't reach them. At startup the wizard queries
  the terminal's default background (OSC 11; the answer doubles as
  capability detection and as the exact restore value) and only if
  answered does it set the default background — margins included — and
  paint cell grounds; the original is restored on exit, including the
  panic path. No answer → no ground anywhere and body text keeps the
  terminal's default fg. The fixed look must never sit inside a two-tone
  border of the user's own background.
- While the ground is owned, body text takes its fg from the ground fill
  — never the terminal default, which may be invisible on a painted
  ground. Anything that `Clear`s (modals) repaints the ground behind
  itself.
- **One computed colour: a lead's swatch** (the Peer recs room,
  docs/ux-contracts/peer-recommendations.md §1.12). Every other colour is
  a token; the swatch is `hsl(hue, 45%, 60%)` of a hue the server stamps
  on each lead (`kit::theme::swatch`, `swatch_rgb`), drawn only on the
  truecolor tier (`kit::theme::truecolor()`). On the 256 and named tiers,
  and for a lead with no hue, it is DIM: an approximated hue would borrow
  a token's meaning (OK's green, DANGER's red). On the selection slab it
  keeps its hue as its fg over the ACCENT bg. The native window is always
  truecolor.

## Spacing — cells and rows

- One centered content column per screen, `min(width − 4, 74)` cells.
- Cards: 3 rows (border + 1 content row); 4 rows with a description line.
- **Primary buttons are 3-row Rounded frames, no fill** — the frame
  color is the emphasis. Text buttons are 1 row. Modal buttons are 1 row
  (modals are compact surfaces). Never two primaries in one row group.
- Section gaps: 1–2 blank rows.

## Glyphs — text only, no emoji

`▸` forward affordance · `[X]` per-row remove (right of the selection area) · `▏` text caret · `◂` back ·
`[✓]`/`[ ]` checkboxes · `(•)`/`( )` radios · `•` secret mask · `▰▱`
progress · `·` hint separator · `─` rules · rounded box-drawing via
`BorderType::Rounded` · `┴`/`┬` tooltip caret stems (merged into the
border, pointing at the target) · `█▀▄` half-blocks (QR only).

- Checkmark is ✓ U+2713; on restricted glyph sets (the player's Glyphs
  trust system) fall back to `[x]` — same width, same colors.
- Radio dot is • U+2022 — never ● (ambiguous-width; double-wide in CJK
  terminals).
- A seed row's pin (the Auto DJ Seeds sheet, auto-dj clause 64) is ◉
  U+25C9 pinned and ◌ U+25CC not — both narrow, unlike ● — and its menu
  `[⋯]` (U+22EF); a legacy console draws `*`, `o` and `[.]` (2026-11-17).
- A lead's swatch (the Peer recs room's grid,
  docs/ux-contracts/peer-recommendations.md §1.12) is ▌ U+258C: one cell
  in the lead's own hue (Palette), standing in for a tile, never a
  letter; CP437 has it (0xDD), so a legacy console draws it too
  (`kit::theme::swatch_glyph`).
- ◌ U+25CC is also the **busy slot**: a preview resolving or waiting out
  a limit, GOLD, in the Peer recs room's grid, band and sheet; a legacy
  console draws `~` (`kit::theme::busy_glyph`, 2026-11-20). The desktop
  window's sheet draws it as the Studio kit's `busy_ring`, a gold ring
  (2026-12-09).
- `‹ ›` (U+2039 / U+203A, `angle_glyphs`) mark a tab strip's overflow,
  ACCENT and only where there is more that way (Tabs); a legacy console
  draws `<` `>`.
- `ratatui-image` is reserved for album-art surfaces only — never chrome,
  never icons — so screens render identically over SSH and in ratzilla.
- In the desktop window the Studio kit draws its marks as vectors, never
  as glyphs (`studio::Icon`, `window/studio.rs`): among them the cross,
  the plus, the three dots and the grip, and since 2026-12-08 Files'
  back chevron, play's triangle, add next's double chevron, queue all's
  plus, a folder's outline and the filter's magnifier, and since
  2026-12-15 a pager's forward chevron, back's mirror (`Icon::Forward`).
  `small_pointer` is a crumb's step, and `mark_sized` draws the
  transport's marks at any size, their strokes scaled with them. A face
  that lacks a symbol never shows a box for one. **The rating's stars**
  (`star_row`, 2026-12-09) are shapes too, 11 points from one's middle to
  the next, the bar card's pitch, which the card reads from the kit: lit
  whole or by half in the GOLD with a GOLD outline, the rest a DIM
  outline; the star under the pointer keeps its share of fill and turns to
  the text colour, fill and outline, so a star is never drawn set before
  its press (docs/ux-contracts/library-shell.md clause 21).
- **How a copy stands** (Keep a copy's marks,
  docs/ux-contracts/discovery-page.md clauses 113 and 162) is in cells one
  glyph, BOLD in a row's lead: `✓` kept and already yours, `↓` copying and
  stopping, `◷` waiting, `!` failed, stopped and refused, `×` cancelled; a
  legacy console draws `+`, `v`, `~`, `!` and `x` (`keep::mark_glyph`).
  Where egui draws the row, in the desktop window a connected server's in
  every room but Discover, it is a shape in a box of 12 points
  (`copy_mark`, `CopyShape`, 2026-12-22): a check; an arrow down; a clock,
  its hands at three; an exclamation mark; a cross. Their strokes are 1.5
  to 1.9 points wide, standing in for the bold. The ink is the state's in
  either face: ACCENT copying, OK kept, GOLD failed, stopped and refused,
  DIM the rest. It is what tells the two checks apart, and the two arrows,
  so the shape keeps it however its row stands, where a held row's glyph
  takes the selection's colours. The words on a page's line one that say
  how its copy stands have the same ink at rest, as those on a card have,
  and so has Get it's job in a lead's sheet
  (docs/ux-contracts/track-actions.md clause 29).
- Glyphs live in code, never in the locale strings: a string that carries
  one bypasses the console gate (`legacy_conhost`) and draws as a question
  mark on bare conhost. The GUI's `forward_glyph`, `check_glyphs`,
  `bullet_glyph`, `star_glyph` and `angle_glyphs` are the gate; a string
  says the words and the code puts the mark beside them.

## Elements

### Buttons

**The terminal's button space** — a cell carries one glyph, one fg, one
bg, so exactly three shapes exist: a 1-row filled slab (square corners),
a rounded frame (box-drawing corners, no fill), and a fat fill with
quarter-cell soft corners (block elements `▗▄▖`/`▝▀▘` in the button
color). A filled block with truly rounded corners does not exist, and
smooth pill ends need private-use Powerline glyphs (patched fonts) —
banned.

- **Primary — THE STANDARD**: 3-row `BorderType::Rounded` frame, no
  fill; border and `  Label ▸  ` label both fg LightBlue BOLD — the
  frame color carries the emphasis. Hover: border and label brighten to
  Cyan together. Exactly one per screen, bottom-right (in the bottom bar
  where the screen has one).
- **Alternatives** (sanctioned, deliberate, never a third style on one
  screen): the 1-row filled slab for dense contexts; the fat soft-corner
  fill for high-impact moments.
- **Affirmative card** (the wizard's add-folder picker): a 3-row Rounded
  card whose border AND BOLD centered label are fg Green — the add
  action wears the affirmative color. Hover brightens both to Cyan like
  everything else. It sits ABOVE the table it feeds, so it holds one
  spot as rows come and go.
- **Secondary (tall)**: the backward/neutral action beside a primary —
  the same 3-row Rounded frame, border and label DarkGray; hover
  brightens both to Cyan (label BOLD). "◂ Back" is the canonical use.
  Never two primaries in a row group; this is how the second tall
  control stays honest.
- **Text**: 1 row, fg DarkGray. Hover: fg Cyan + BOLD.
- **Modal primary**: 1 row, label fg LightBlue BOLD (no frame — modals
  are compact); the SAFE choice gets it. **One that goes off** (Where
  copies land's Save until something changed and the layout is valid):
  DIM, no click rect, no hover — the accent is what told it from an idle
  button, so its absence reads — and, as the disabled primary below, a
  tooltip saying why ("nothing changed yet", "fix the layout first"). The
  hand may still rest on it; Enter does nothing there. Keep a copy's
  primary goes off while the press it sent is out, its words saying so
  (`[ Adding… ]`, `[ Retrying… ]`) and no tooltip: it comes back on its
  own when the server answers.
- **Disabled**: the primary frame with border and label fg DarkGray, no
  `▸`, no click rect, no hover, no hand cursor — but it DOES register a
  tooltip whose text says why it's disabled ("Add a folder first"), the
  one exception to disabled inertness. **Text buttons are never
  disabled — hide them instead** (a gray text button is indistinguishable
  from an idle one in 16 colors). One logged exception (2026-11-17): the
  Auto DJ Seeds sheet's `+ Add song`, a list's last row, rests DIM and
  inert — no click, no stop, no hover — while its list can take no row or
  the library on screen is not the room's server (auto-dj clauses 64–65):
  its place says where a song would go, and the `+` and the list's rows
  above it tell it from an idle button.
- Every clickable registers a click rect, participates in hover, and
  joins the OSC 22 hand-cursor set (see the pointer contract under
  Behavioral rules).

### Key word
A text button whose first word is its key — "x cancel copy", "d change",
"c choose again", "a add to queue": 1 row, fg DarkGray, hover fg Cyan +
BOLD, its click rect its own cells (the key letter included), and a
click does what the key does. **Drawn only where its key works, and the
key works only where it is drawn** — a modal names every key that acts
in it, and no key acts unseen (the one pause: while a press is out the
words stay and every key but Esc waits, as nothing else moves). The
letter never translates ("x Kopie abbrechen"); the words do. A row of
them stands from the left, three cells apart; beside a modal primary
they share its row, and take the row above where the two would come
closer than three cells. No tooltip (self-evident). Like a text button
it hides rather than going grey. First consumer: Keep a copy's window
(discovery-page clauses 105–110). (Two logged exceptions, both Add from
YouTube's: its Files door — `y` opens its window under every word its
spot shows, with no letter on screen, the door word a door rather than a
key word; add-from-youtube clause 30 and its 2026-11-03 log — and its
room's press: a nav room has no back for Esc to take, so while the press
is out every typed key waits and Esc is the shell's, the nav's rows the
way on; clause 20 and its 2026-11-09 log. And since its 2026-11-10
redesign that room draws no key words at all: its controls are words —
with `▸` where they open something — and whole rows, the letters still
acting only where their control is drawn and named on the tips line, by
the key words the page shows without their key; clause 72.)

**On a room's header line** (since 2026-10-27; first consumer: Keep a
copy's "keep a copy" on a connected server's album page, artist's wall
and Files folder, discovery-page clauses 153–155) a key's word stands 3
cells after the line's left run — the way back, the title, the count or
the crumb — and the right-aligned count or pager keeps its place: its
words alone in the ACCENT, the key unnamed (the user's 2026-10-28 call;
the tips line names it), BRIGHT + BOLD under the pointer. It adds
no cells to the room: no reserved space before it shows, nothing shifts
when it does. Its click is the key with the room's cursor stowed, so it
is drawn only while the cursor is stowed (a held row's key is the row's,
named by the tips line instead) and while the room has the keys (not the
queue panel, not a filter taking text) — and the line is planned with its
cells whenever the page has it this visit, so hiding it blanks those
cells and moves nothing else. Under a modal, a popup or the quit's gate it
stays where it stood, at rest: no press, no light (since 2026-12-22; it
was hidden there). Once drawn it stays for the visit, whatever its right
does meanwhile: a press then says why it no longer works. **Its state
form**: where the thing the key acts on has a state of its own (a copy
waiting, running, kept, failed), the state's words in their token stand
in the word's cells instead, a button while the key's right holds (hover
BRIGHT + BOLD, its click the key's) and plain text once it is gone. **Its
give-way**, while the line would leave fewer than 2 cells before the
right-aligned part, each step only as far as needed: a trailing
qualifier (" · read-only"), the count, the way back to its glyph (`◂`,
still Back), the subject to a 12-cell floor (a title from its tail with
`…`, a path by whole leading segments; a credit beside a title first,
and a credit that goes whole gives back what gave way for it), and last
the word or its state — the key still works. **In the desktop window**
(2026-12-22) the word or its state is a **spot** on line one, drawn by the
drawer of Add from YouTube's door under a name of each page's own
(`HeadSpot`, `gui/browse/egui_view.rs`), so a press aimed at one is never
another's. Its words are in their token at rest, and in TEXT and the
semibold under the pointer, with the hand and no tooltip. It has the room
of the wider of the two faces, so nothing on the line moves as it lights,
and on a peer the room of the widest it may say, so nothing else moves as a
state takes the word's place and changes with no press. What leads its words,
its place, and what gives way for it, in points, are
docs/ux-contracts/library-shell.md clauses 13, 38 and 40's.

### Tabs
One row, under the screen's state line (or first, on a page with none): the ACTIVE tab is a 1-row filled
slab (bg LightBlue, fg Black BOLD, one cell of padding each side) — the
kit's sanctioned dense-context button shape, so no third button style
appears — and the others are text buttons (fg DarkGray; hover Cyan +
BOLD), two cells apart. `←`/`→` and clicks switch; the pane beneath keeps
one fixed height whatever the tab, so nothing below it moves. The tab
row's right edge may carry the active pane's one-line note (the log's
"newest first"), dropped when the row is too narrow. First consumer:
the admin panel's Discovery room. The MP3 Player page's port tabs are the
second: each tab wears its board's mark after the name (✓ ok, ! and ✗
gold, ? and … DarkGray, a write's percentage in the accent; on the slab
the mark takes the slab's colours), and the right edge carries a count or
a text button (Update all).
**A strip wider than its row scrolls by whole tabs** (the Peer recs
room's peer tabs, docs/ux-contracts/peer-recommendations.md §1.5): a tab
that does not fit whole is not drawn, never cut mid-word. `‹` at the
row's first cell and `›` at its last, ACCENT, stand only where tabs are
hidden that way (the first tab in view then starts two cells in); each
click on one scrolls one tab and moves neither the selection nor the
keyboard's stop, and a key that moves either scrolls it into view. The
one exception: a single label wider than the whole row is clipped with
`…` and drawn alone. Widths are cells (`kit::width`). The strip's
**keyboard stop** is the kit's cursor: the held tab wears the slab, and
the selected tab, while the stop holds another, reads ACCENT BOLD (the
active nav row's idiom); a tab with no action (a pending or refused one)
is skipped. What the strip holds by position — the stop, the first tab
in view — is held by the tab's identity, so a refresh that reorders the
tabs moves neither.

### Dropdown
A choice among many that has one home on the screen: the current value
as the control — `This month ▾`, the name in the row's own weight, the
chevron DarkGray (`v` on the legacy console), both BRIGHT + BOLD under
the pointer — and, on click or its key, a list hanging from the name's
first cell: a Rounded frame (`frame_at`: `Clear`, ground, border in the
accent — DarkGray where the control is chrome, as the GUI header's
server switcher), kept inside the screen, `Surface::overlay`-registered.
Rows: the current value wears `•` (fg LightBlue), the keyboard cursor
the accent slab, hover BRIGHT + BOLD. A click on a row picks it and
closes the list; Enter picks the cursor; Esc, the key again, or a click
anywhere else closes and keeps — the whole screen registers that close
under the rows. No title bar, no `[X]`. Consumers: the GUI header's
server switcher, the stats page's period, the Auto DJ room's First song
row — a row whose chevron is `▾`, the list hung under the row with its
right edge one cell past the chevron — and, hung from a modal's row and
from a text button, the two Recently played lists (songs, not values: no
`•`, a title and its artist DIM; at most twenty, as many as the place
affords showing at once — ↑ ↓ and the wheel walk the cursor and the
window follows it). In the desktop window the empty queue's Recently
played list is the Studio kit's hung list (2026-12-09;
docs/ux-contracts/library-shell.md clause 27): the panel's fill, the
accent's hairline and the lifted shadow, 28-point entries, the
keyboard's song in the accent's fill, the pointer's raised; the First
song question's stays the cells'.

### Context list
The verbs a thing has beyond its one hover verb, hung from the thing
itself — the Discover room's connected-server tile (its list: Play album ·
Queue album · Keep a copy… · Open on {server}; discovery-page clause 103).
The Dropdown's frame and grammar: a Rounded frame (`frame_at`: `Clear`,
ground, border in the accent) from the thing's first cell, one row under
it, kept inside the room, `Surface::overlay`-registered so the covers it
touches draw as the mosaic; no title bar, no `[X]`. Rows are verbs, not
values — no `•` — each a text row with its key DIM after the label where
it has one (`Queue album  a`; Keep a copy… names none and wears the
ACCENT); the keyboard cursor
wears the accent slab, hover BRIGHT + BOLD. A **right click** on the
thing, or `m` with the hand on it, opens it; ↑ ↓ walk, Enter or a click
picks and closes, the rows' own keys act from inside it too; Esc, `m`
again or a click anywhere else closes and keeps. A row whose verb is not
on offer is not drawn (hidden, never grey). The track-actions sheet stays
the modal for a song's verbs; a context list is for a thing that is not a
song row.
**Hung from a modal's row** (Open elsewhere's links from the
track-actions sheet, discovery-page clause 140): the same frame and
grammar inside the modal — its last line level with its row, rising over
the rows above (never past the modal's title row, scrolling past that
with the kit's bar on its right border), clear of the `[X]`; DIM
UPPERCASE heads between groups, the items indented under them, the held
one in the plain selection colours and the hovered one BRIGHT — neither
bold (the board `TermCopies` G); the row
it hangs from gives up its slab and wears ACCENT BOLD while the list
holds the keyboard's; Esc or ← folds it and the modal stays, and so does
a click anywhere off it, the modal's own rows and close among it — the
grammar it already names, which Open elsewhere's list now keeps too
(2026-12-09; before, a click beside it worked the modal's row there). In
the desktop window it is the Studio kit's hung list over the modal
(docs/ux-contracts/library-shell.md clause 26): its items still under
their heads, 16 points further in, the heads in the small capitals, the
held one in the accent's fill; as wide as its widest line, 256 points at
least, but never over its row's label, its lines then cut with an
ellipsis.
**On a seed row** (the Auto DJ Seeds sheet, auto-dj clause 64;
2026-11-17, the canvas "Auto DJ Seeds · Desktop", A-Drift): the list
serves a song row — the one exception to "a context list is for a thing
that is not a song row": a seed row's verbs (move it to the other list,
remove it) are the sheet's own, not the track-actions sheet's. Opened
from the row's `[⋯]` (Space or a click; `m` with the hand on the row's
pin or its `[⋯]` — no right click, the `[⋯]` being the pointer's way
in), it keeps the hung list's grammar with three more exceptions to the
rules above: it hangs **one row under** its row, its right border on the
`[⋯]`'s `]`, flipping above the row where it would pass the sheet's last
inner row — the board's placement, not the modal row's rising one; a
verb **not on offer right now is drawn DIM and passed by the cursor**,
never hidden — a move a full list cannot take now may be taken a moment
later, and the verbs keep their places; and **Remove is DANGER at rest**,
BRIGHT BOLD under the pointer. Esc, ← or `m` folds it, as a click
anywhere off it does, and the sheet stays; while it is down the sheet's
hand is not drawn and the wheel rests.

### State line
One row under the header, on rooms that watch a live thing: `• word` in
the state's color and BOLD — Green when it is well, Yellow while it is
getting there or recovering, DarkGray when it is idle — then plain
facts separated by ` · `, the one that matters most first. The facts
after the state are optional and drop from the RIGHT when the window is
narrow; the state itself is never clipped. Under it, while something is
in progress with no estimate, the scan widget's all-dim bar
(`▱` × 10, DarkGray) and a LightBlue present-progressive sentence — never
a fake percentage. The radio dot `•` is the glyph (never `●`).

### Text input
Label above (fg DarkGray, UPPERCASE, small). 3-row Rounded card: idle
border DarkGray; focused border LightBlue with the `▏` caret after the
value (Cyan is reserved for hover and the active rename chip). Secrets
render as `•` repeat (the mask maps 1:1, so the cursor shows truly).
Fields run on the SAME line editor as the path field. Click focuses;
the card hovers (border → Cyan) before it focuses; Tab/↓ cycle fields
(the editor never sees them).
The name chip brightens under the pointer like every clickable —
hover fg Cyan + BOLD (a selected row keeps its bg; only the fg
brightens). Inline chip edits run on the SAME line editor as the path
field (tui-input: mid-line cursor, Home/End, ctrl word ops; the chip
windows around the cursor), with the vpath charset enforced at the
event gate — a-z 0-9 dash, uppercase folds, everything else typed is
dropped — so the draft is never illegal. They commit on BLUR: Enter
commits, Esc cancels, and a click anywhere outside the active chip
commits too — then the click proceeds as normal. Re-clicking the chip
being edited never clobbers the draft.
**An inline input outside a modal** (the Discovery room's befriend box)
is idle until focused — a click or its own key focuses it, the border
turns LightBlue and the caret appears — and while focused it takes every
key: the tips line speaks for the field alone, Enter submits, Esc gives
the keys back to the screen. Unfocused it never steals a letter, so the
room's single-key actions keep working around it. (A logged exception:
Add from YouTube's room and Files window open with their link field
holding the keys — a paste is the way in — and give them back once a song
is found or on Esc; add-from-youtube clauses 11 and 31 and its 2026-11-03
log. Another: Search's box opens by itself where a search is the next thing
to do, nothing searched on the session yet or the last search failed;
search-room clause 1, 2026-12-17. Add from YouTube's sheets are the model
for a text input in a modal: the bordered card, ACCENT with the caret while
it has the keys, its label DIM over it — clauses 16 and 53. Add torrent's
link box is the same card but keeps the rule: the room opens with the hand
stowed, and a paste is taken whole wherever the hand is — add-torrent clause
6; its Metadata and Destination sheets and its typed picker wear the card
too, clause 16.)
**The caret blinks in the GUI player** (2026-09-23): the `Surface` keeps a
blink clock — `caret_touch()` on every key and click, `caret()` answers
the phase as a field draws (half a second on, half off, `CARET_BLINK`,
solid from the last touch), `caret_next_flip()` lets the event loop land
its next frame on the flip — and `kit::input_display_blink` withholds the
`▏` in the off phase while keeping its cell, so the line never shifts.
Drawn by the app rather than lent to the terminal's cursor on purpose: a
terminal profile can veto a DECSCUSR blink (kitty's interval 0, WezTerm's
rate 0, Alacritty's `Never`, Apple Terminal ignoring the escape), and a
caret that only sometimes blinks is worse than one that always does. The
wizard, the admin rooms and the web shell still draw the steady `▏`;
they can adopt the clock the same way.
**A field in the desktop window** is the Studio kit's `field_look`
(`window/studio.rs`, 2026-12-08): one look at any height and size, the
ground in a hairline, the accent's while it holds the keys and a brighter
one under the pointer, a magnifier and a clear inside it where it has them,
the input method's words underlined before a steady caret in the accent, the
line windowed to the caret. What is being composed belongs to the field it
is typed in: a press types it there as it stands before it acts
(2026-12-22). A press on the rows that those letters narrow lets them go
instead: typed first, they would put another row under it (2026-12-23). So
does any press while the header's server menu is open, which the first letter
typed would close. A list tells the window its rows beside its field's caret
(`Surface::note_narrowed`, on the pages `studio::Table::narrowed`), on a
page to the point, for a cell may hold the foot of the field and the first
row's top, and with the 5 points round them where egui takes a press for a
row's; in a `Dialog` without those, for its own ground takes a press there.
`field_box` is that look at the pages' size with a press of its own
(the admin rooms, the MP3 tab, the setup window); the filter of Files and of
the list rooms, one field in both (`gui::browse::egui_view`, 2026-12-15),
draws the look alone and is sensed through the Library frame's gate
(docs/ux-contracts/library-shell.md, clauses 14 and 31). So does the track
sheet picker's New playlist field (2026-12-09, clause 24 there): the look at
14 points, its words by their capitals level with its Create button's beside
it, taking no press of its own. And so does Search's box (2026-12-17,
docs/ux-contracts/search-room.md clause 32): the admin rooms' search field,
34 points tall with a 14-point magnifier, its words at 14 points by their
capitals, sensed whole through the same gate, with no clear.

**A settings room's rows: one row per setting, one sheet behind each**
(the Auto DJ room, from the canvas "Auto DJ Panel · GUI", 2026-11-10, and
its FILTERS and MATCH from "Auto DJ Seeds · Desktop", 2026-11-17;
auto-dj contract clauses 40–59. Before: the E′ board of 2026-09-23 — every
control on the page at one value column, and a help line under the body).
The room is a column of rows at ONE width — the room's own at a hundred
columns (47 cells), up to a fifth more in a wider room, and past that the
whole block (title row, button, headers, rows) centred in the room rather
than left at its edge — under DIM UPPERCASE group headers: a row is its **name** at the
left, its **value** ending two cells before the row's last, and a chevron
on the last — `▸` where it opens a sheet, `▾` where a list hangs under
it. The value says the setting's state in the row's own words and wears
its tone: DIM at rest ("Any", "Off"), **OK** while the setting is doing
something, **GOLD behind `!`** where it wants attention. The keyboard's
hand is the accent slab the row's width; the pointer makes the name and
the chevron BRIGHT + BOLD; a click or Enter opens. A setting that is a
plain yes or no keeps its `[✓]` on the row — a switch needs no sheet —
and its explanation DIM under it where it has one (Learn from skips;
Harmonic mixing's line went 2026-11-17, auto-dj clause 45).
- **A sub-row** (Learn from skips and Seeds under Sonic similarity,
  2026-11-17; auto-dj clause 59) is a row of the same grammar with its
  name two cells in, and its explanation, where it has one, four cells
  in. While the row it belongs to is off or gated it rests **in place**,
  DIM whole — name, value or switch glyph, chevron — with no click, no
  hover, no tip, and the keyboard walks past it; it never hides, so rows
  never move.
- **A row the server cannot do stays in its place**, DIM whole: its
  reason ("Needs server 6.25+", "Discovery off", "Not on peers") stands
  where the value would, ending at the values' column, with no chevron
  and no click; the keyboard walks past it. Where a locale's reason is
  longer than the value's cells, the name gives its cells up — the reason
  is always whole. Rows never move.
- **The room never scrolls.** Its rows stand whole from the floor up
  (100×24); spare rows come back in a fixed order as the window grows,
  each whole or not at all — a sub-row's explanation, the tall button,
  the blank rows between groups, the blank rows around the button
  (2026-11-17; before, the blank rows came first and a hint line after).
  Where even the rows cannot all stand (100×24 with the tips line and
  the Auto DJ room's Play from), the group headers fold first.
- **The sheet** is the kit modal (66 cells; over the room, or the band the
  mood Filters use where the room is short): the row's name on the top
  border and the value after it, in its tone, **following the draft**;
  `[✓] On` first where the setting has a switch, and what the switch
  gates DIM and unclickable while it is off; one DIM help line; the foot
  `[ Done ]` at the right, with a DIM `clear` three cells to its left only
  while something is set. No `[X]`. A sheet edits a **draft**: Done, Enter
  and Esc all close it and apply the draft whole; a sheet closed as it
  was opened writes nothing — except the Auto DJ Seeds sheet (auto-dj
  clause 64), which applies each press at once and whose Done, Enter and
  Esc only close, and which carries no value on its border. Tab and the
  arrows walk its stops, Space presses the one under the hand.
- **A bar in a sheet** is the volume widget's (`- ▰▰▰▰▰▱▱▱▱▱ +  4 songs`):
  **a cell a step** — the bar is as many cells as the setting has steps
  (25 songs, 20 BPM), or a whole number of steps a cell where that would
  not fit (the match's 30–80 % at two points a cell). `-` `+` and ← →
  step, a click on a cell sets.
- **A typed value in a sheet** (Length's two bounds): the name, `-`, the
  text ending at one column with the caret after it, `+`; the field types
  at its end, so ← → are its steps; a text that does not read shows GOLD,
  with no mark, and Done leaves the stored value alone.
- **A text line in a sheet** (Skip words) is the Text input card itself,
  holding the keyboard from the start, with a tall `+` frame a cell to
  its right for the pointer: DIM and inert with nothing typed, the accent
  (BRIGHT under the pointer) once a word is on the line, a click adding
  it as Enter does. The `+` is the pointer's alone, as a bar's ends are.

### Path input + completion
Suggestions under the input, max 6 visible — the list WINDOWS around the
keyboard cursor (the same viewport the folders table uses), with the
kit's scrollbar on overflow (wheel and ▲▼ clicks scroll; typing resets
the window). Rows: idle DarkGray, hover Cyan, keyboard-selected bg
LightBlue fg Black — the selected row is always in view. Tab completes
(longest common prefix, then cycles; Shift-Tab cycles back); ↑↓ pick;
Enter submits the text as typed; suggestions are clickable. Listings
are read locally (std::fs), loaded on the worker —
typing must never block. **Completion is LOCAL** — the wizard is a
same-machine first-run tool, and its primary affordance (the native
picker) already speaks the local filesystem, so every path affordance
agrees: typed completion, the fallback TUI browser, and the picker all
browse the wizard's machine, and `~` is the USER's home (expanded
synchronously as typed; a bare `~` gains its trailing separator, so
the preview lands INSIDE the home, not in its parent). The server validates every folder at commit —
the honest failure point for docker-from-host or remote-server setups,
where local paths may not exist server-side (a caveat the native picker
always had). Listings still run on the worker: a dead network mount can
hang read_dir. The input line is a REAL line editor
(tui-input): ←/→ move the cursor, insertion is mid-line, Home/End and
the ctrl word ops work; the display windows around the cursor (clipped
edges render `…`). Tab always completes; Right completes only from the
END of the line — anywhere else it is the editor's cursor key. An EMPTY
input suggests nothing (bare Tab must not fill in home entries). The input tail-scrolls: a value wider
than the field renders as `…<tail>` so the typed end and caret stay
visible. A listing failure for the CURRENT dir-part
renders in the modal in error gold ("! could not list <dir>: <the
server's words>") — silent emptiness reads as "no autocomplete";
failures for dirs already typed past stay quiet.
**A folder on a server** (the Discover room's Where copies land,
discovery-page clause 143) is not completed but **listed under a
button**, "Start from an existing folder…" ("Hide folders" while open):
THAT server's file explorer, asked on the worker one folder at a time,
each once while the modal is open — never this machine's: the place is
a library on the server. Under the button, two cells in, a DIM head of
crumbs alone ("copies › from-peers": the rows and the bar say how
many), then up to 3 rows (the modal's 22-row cap; the kit's bar past
them): "Up to {parent}" first inside a folder, then the folders — the
held one the selection slab, hover BRIGHT, the folder the layout starts
in BOLD — and one DIM note: "Looking up…", "No folders in here",
"“{folder}” isn't there yet · the first file creates it" (by its name:
the folder the layout starts in, typed, absent from its parent's
listing), or GOLD for a listing that failed ("! Couldn't list this
folder: …", the head naming it) and for a folder whose name has a brace
("! “{folder}” has a brace, so a layout can't start in it") — each
tooltipped only where clipped. ↓ walks into the list and
↑ from its top back to the button; Enter, Space or a click on a row goes
into it and makes it the start of the layout (Custom's leading folders;
the layout's own folders follow) — nothing is typed into a path field,
and no Tab completes. Esc closes the list before it means Back.

### Links
fg LightBlue + `Modifier::UNDERLINED`; hover fg Cyan + BOLD. Click opens
the browser (the `open` crate) through an ordinary click rect. Label the
action; never print long URLs (short host in DarkGray parens when the
destination matters). Real OSC 8 hyperlink escapes are NOT part of the
standard — ratatui cells cannot carry them.

### Checkbox / opt-in row
4-row card: `[✓]` fg Green / `[ ]` fg DarkGray · label BOLD ·
description fg DarkGray indented 4 cells. The card hovers like every
clickable (border → Cyan); the LightBlue border marks the KEYBOARD
cursor only — ↑/↓ pick it up, click toggles without selecting, Space
and Enter toggle under the cursor. No tri-state. **In a modal's grid**
(the mood filter modal's tags, library-rooms clause 32) a checkbox has no
card: `[ ]` DIM and its label TEXT, ticked `[✓]` OK with its label OK
BOLD, a stop of the grid's keys (Modal).

### Radio group
One card per group, DarkGray UPPERCASE group label, one row per option:
`(•)` fg **LightBlue** on the chosen row (choice semantics — Green means
on/affirmative), `( )` fg DarkGray otherwise; chosen label BOLD; inline
`— description` fg DarkGray. Exactly one chosen, always; choosing is not
toggling (clicking the chosen row does nothing). Radios for 2–4 options;
5+ becomes a list picker. (One logged exception: Where copies land's
layouts, whose fourth and fifth radios are "Same folders as the server"
and a library's own layout — discovery-page deviations, 2026-10-21 and
2026-10-22. It has no card and no group label since 2026-10-24 — the
names say what they are, and a radio carries no layout beside it (the
path above it shows what a preset makes); its last radio, Custom, opens
its line editor under the folders button, EMPTY with a DIM hint after
the caret, then its variables — no help line: the phone's sheet,
2026-10-23, trimmed 2026-10-24.) (Another: Keep a copy's
choice — discovery-page clauses 106–107, deviations 2026-10-24 — has no
card and no group label, the radios saying what they are, and its
checkbox, "Only the 1 album you don't have", standing under the last
radio, is **the group's fourth stop**: choice semantics, so ticked it is
`[✓]` fg LightBlue with its label BOLD, not the checkbox's Green; it is
ticked from the start and keeps its own tick whatever the choice, so ↓
onto the radio above lands on it while ticked, ↑ unticks it, ↓ ticks it
again and a click toggles it.) **Choices side by side**
(`(•) music   ( ) copies`, the Auto DJ sheets' rows and Where copies
land's libraries — no label there, the hand showing on the chosen name
ACCENT BOLD): one row, three cells between, the chosen `(•)` OK and
its name BOLD, ← → choose and a click chooses; where they would not all
fit the row starts at the chosen one behind `…` (that cell a click that
steps back), and only a choice with room for its dot, a space and a
cell of its name is drawn — the last clipped at the last cell, the rest
← →'s alone, never over the border (Where copies land's rule; the
Auto DJ sheets stand theirs at fixed columns of the 66 cells, measured
to hold every locale's words). (Logged exceptions in the mood filter modal, library-rooms
clause 32 and its 2026-10-31 log: its **mood scales** are radio rows that
may stand with **none chosen** — pressing the chosen value lets it go —
and wear `(•)` OK with the label OK BOLD, green meaning "a mood is on";
its **level and Sort** stand side by side with the Radio group's ACCENT
`(•)` and a TEXT BOLD label, not the side-by-side OK, so green never
marks them. A **resting radio** — the Sort's Match while no mood is set —
is DIM, glyph and label, with no click, no hover, no hand stop and no
tooltip, the minimal-text waiver of the disabled control's tip; the
group's other radio shows pressed, and the resting one wakes, still
chosen if it was, when what it ranks by exists.) (Another: the Add from
YouTube Files window's subfolders, `(•) Right here   ( ) Album …` — in
the sheet its `Saves here` row opens, two to a row; add-from-youtube
clause 32 and its 2026-11-09 log — wear the Radio group's ACCENT `(•)`,
a layout's dot, not the side-by-side OK.)
**On a line of fields and text buttons in the desktop window** one of a
few is the Studio kit's `LowSwitch` (`window/studio.rs`, 2026-12-15): 24
points tall, the words side by side as they are written, 12.5 points in
the body face, in a strong-edged hairline on the panel's fill with a
hairline between two. The one chosen is raised, with a 2-point ACCENT rule
at its foot and its word ACCENT; the others are DIM, raised with the word
TEXT under the pointer. No word changes its weight, so nothing in it
moves. Its face says how much room each word has either side. The pages'
`segmented` is its taller kin, in capitals. Genres' Tags · Generated ·
Both wear it (docs/ux-contracts/library-shell.md clause 31), which are
toggle words in the cells, the kind on screen OK.

### Toggle chips
Some of a few, each on or off by itself, where a radio group or the
`LowSwitch` is a choice of one: Search's five classes
(docs/ux-contracts/search-room.md clauses 13, 14, 30 and 33). A press
flips the one it is on. They have a hand of their own, by the list-cursor
law: no chip wears it until ←, → or `t` brings it up, ← → move it, and `t`
flips the chip under it.
In cells they are toggle words on one row, two cells apart, one where the
row is short: on is OK + BOLD, under the pointer too, so that the press
that puts it out shows; off is DIM, BRIGHT + BOLD under the pointer. **The
held one's slab is in the chip's own state** (2026-12-17, a logged
exception to the selection's colour): bg OK while it is on, bg DIM while it
is off, its word ON-ACCENT + BOLD. On the one accent slab on and off looked
alike, and the hand hid the very thing its key changes. On 16 colours the
off slab's word is not BOLD, for some terminals draw bold black as the dark
grey it would stand on.
In the desktop window they are the Studio kit's `ToggleChips`
(`window/studio.rs`, 2026-12-17): 20 points tall, a 6-point lamp 7 points
in, the word 6 after it as it is written, at 12.5 points in the body face,
7 after that, and 6 between two. On, the lamp and the word are OK; off, the
lamp is unlit and the word DIM, TEXT under the pointer; no frame, no fill
and no tooltip. The hand is the kit's cursor look, the raised fill and the
accent's ring, the lamp and the word keeping their state inside it, an
unlit lamp drawn a shade that shows on that fill. No word changes its face
or its weight, so nothing moves. Short of room the air closes to 4 points
all through, then the words shrink by half a point at a time to 11, and
only then are they cut, all of them, each to its share.

### Letter strip
`#` and A to Z over an alphabetical list of 25 rows or more
(`STRIP_MIN_ROWS`), `letter_strip` in cells: one row, a letter every other
cell, or every cell where the room is short of that. A letter some row
starts with is TEXT, the others DIM, BRIGHT + BOLD under the pointer. Every
letter is live: a press goes to the first row under it, or under the
nearest letter that has some (`snap_bucket`), and its tooltip names the
letter it lands on. A pointer's tool: it seats the cursor without lighting
it, and no key works it (docs/ux-contracts/library-rooms.md clauses 10–13).
In the desktop window the Studio kit's `letters` (`window/studio.rs`,
2026-12-15) draws it on a line of 20 points: 27 targets side by side over
the width it is given, 12 to 20 points each, raised under the pointer with
the letter in the semibold.

### Pager
`◂ 3/15 ▸` (`< >` on the legacy console) ending line one of a page that
turns and never scrolls: the album walls. The page and the pages are DIM.
An arrow with a page that way is ACCENT, BRIGHT + BOLD under the pointer;
at an end it is DIM and takes nothing. It is not drawn with nothing to
page. No tooltip. In the desktop window (2026-12-15) the arrows are the
back and the forward chevron in slots of 20 points, TEXT under the pointer,
and the words have the room of the widest page, so an arrow never slides
from under the hand pressing it as the ninth page turns to the tenth.

### Card
An album on a wall: its cover, its name, and a line under that, DIM. On a
connected server an album that has a copy says how it stands in that line's
place, in the state's own ink (docs/ux-contracts/discovery-page.md clause
162): in cells the word behind its glyph, which "copying…" and "stopping…"
have none of (`keep::mark_word`), in the selection's colours on the
keyboard's card; in the desktop window as on a page's line one (2026-12-22;
`keep_doors::mark_words`, `spot_look`), "! " before a trouble and the kit's
check of 10 points, 6 clear, before kept and yours, its ink kept however the
card stands. It is no control. In cells the
cover is 12 by 6 and the cards stand 2 columns and a row apart, the name
BRIGHT + BOLD under the pointer. In the desktop window (2026-12-15) the
cover is 96 points square with corners of 3, a hairline in the strong edge
until there is a picture, the name 13 points on the 16 under it and the
other line 12.5 on the next, both cut with an ellipsis at the cover's
width; the columns share the room's width. Under the pointer the card
stands on a raised tile that reaches past it, its name in the semibold. The
tile is paint: the card's own box takes the press. One press opens the
album; a card has no verb, no right press and no tooltip
(docs/ux-contracts/library-shell.md clause 37).

### List cursor
**Selection is the KEYBOARD cursor, nothing more** — in every list of
rows: the folders table, the file browser and the library rooms, the
playlists, the queue panel, the album wall's cells. (The saved-servers
room is the one exception: its row click is a choice the verbs line under
the list acts on, so that row stays lit.)
No row is highlighted when a list appears, and the pointer never
highlights one: a click acts on its row directly (opens, plays, queues,
removes) and puts the keyboard's hand down. Only a **walking key** picks
the cursor up — ↑ ↓, PageUp PageDown, the wall's ← →. The first press on
a stowed cursor SHOWS it where the list keeps it and moves nothing; the
next press moves it. A list with a resting place of its own picks up
there — the App's panes rest on the first row past `..`, on the row a
click last acted on, on the trail's row after Back; the queue on the
playing row — and a list with none (the Settings rows, the sonic setup)
picks up at the top on ↓ and at the bottom on ↑; the Auto DJ room picks
up on Start / Stop on ↓ (Preview is the row above it) and on its last
row on ↑. Typing
into the bar's filter picks the cursor up too, and so does the Enter that
asks a search — the narrowing IS walking the list — so type, Enter, Enter
opens the first match. **Esc stows it**, before Esc means anything else in the room
(Back, handing the queue's keys back); a row click stows it; a room
opens with it stowed. (Logged exceptions, add-from-youtube: its room
opens with the link field holding the keys — the 2026-11-03 log — and
Files' cursor is seated lit and held on the row an add made or the song
Show in folder went to, clauses 34 and 42.) **The row verbs want the
cursor up**: Enter, `a`, `N`, `P`, `d`, `<` `>`, `e`, `x` do nothing while
it is stowed (`m` falls to the playing track), so no key ever acts on a
row that is not lit. Nor does a drill or a climb leave a held cursor off
screen: in Files, back by `◂`, h or Backspace brings the row it came
through into view, and Enter into a folder the held cursor, as the
library rooms' Back does (2026-12-08; before, both kept the old scroll,
and Enter, `a`, `N` or `P` could act on a row out of view), and as Enter
into a genre does since 2026-12-15, which kept the genres' scroll, and
Search's Enter and way back since 2026-12-17. Nor does the cursor rest on a
row a room hides: in Search a class switched off hands it to the next that
shows, and the walking keys, PageUp and PageDown among them now, go by the
rows on screen (docs/ux-contracts/search-room.md clause 15). Opening
Search's box stows the cursor, for the box takes its keys: nothing is lit
that no key works. The wheel and the thumb move the list and not the
cursor, so they can take a held row out of view, and the row verbs act on it
there still; the next walking key moves the cursor and brings it into view.
Keyboard-selected row: bg ACCENT fg ON-ACCENT; hover only brightens. The
tips line, when it is on, names how to pick the cursor up while it is
stowed and the row verbs only once it is up. `ListView { scroll, reveal,
held }` carries all three across frames — `pick_up`, `stow`, and
`shown(cursor)`, the row to paint: the list's cursor gated by `held`. The
viewport's reveal keeps using the real cursor, so a click's drill still
scrolls the new listing to its top. In the desktop window the kit's
`ModelRows` (`window/studio.rs`) draws the cursor from the same
`ListView::shown`, over the window the model keeps; it never scrolls by
itself (Files' rows, 2026-12-08, the list rooms', 2026-12-15, and
Search's, 2026-12-17). A face
that takes its presses another way draws a row's look alone,
`list_row_look` (2026-12-09): the keyboard's cursor the raised fill and
the accent's ring, else the raised fill under the pointer — the track
sheet's rows and the picker's names, and the kit's own list rows through
it. A browse room's row starts with a **lead slot** of 20 points, one mark
on its middle or none: the playing track's triangle, else a copy's mark,
else a folder's outline (docs/ux-contracts/library-shell.md clause 15). It
is no control, and the row takes its presses (Tooltip, below).

**On a grid** (the album walls) the cursor is a card. ↓ goes to the next
card and ↑ to the one before, over the rows' ends and held at the page's,
so every card is in reach (2026-12-15, the owner's ruling: they went a row
at a time, and left the cards inside a row out of it). ← → and PageUp
PageDown turn the page, the cursor up on its first card: a page turn is its
own feedback, so a stowed cursor's first one turns too. In cells the card's
name and the line under it wear the selection's colours; in the desktop
window the card's raised tile wears the accent's ring, under the pointer
too. How many cards a page holds is one answer for the keys, the presses
and the draw (`albums::grid`).

### Table
ratatui's `Table`: header row fg DarkGray UPPERCASE over a single `─`
rule row (no vertical separators, no zebra). The rule spans the FULL
row — the selection area and any trailing control column ([X]) alike. 1-line rows, 2-cell column
gaps, text left / numbers right, `—` fg DarkGray for missing values, `…`
truncation at the cell edge — except PATHS, which truncate with a
LEADING `…` so the leaf stays visible (ten identical prefixes say
nothing), and a clipped path hangs its full text on the row's tooltip
(validation problems outrank it). Keyboard-selected row: bg LightBlue fg
Black; hover row fg Cyan. At most one intent-colored cell per row.
Overflow: `Scrollbar` right edge (track `│` DarkGray, thumb `█`
LightBlue, `▲▼` endcaps DarkGray), only when rows overflow. Empty
state: the header and rule stay on screen, with one DarkGray
parenthesized line where the first row would be — "(nothing added
yet)". **The whole
bar is live**: endcaps step one row and HOLD-REPEAT while pressed
(400ms pause, then ~60ms cadence, until mouse-up), track cells JUMP
proportionally to the clicked position, a track press arms a THUMB
DRAG (ridden on mouse-drag, released on mouse-up), the wheel scrolls,
and the bar brightens under the pointer (thumb and endcaps → Cyan)
like every clickable. **A click registered over the bar after it takes
the press**, as over a drag region (below), so a modal's guard or an
open menu's catcher never arms the bar beneath it: the press that
closes a modal holds no arrow and drags no thumb under it.
**A bar interaction CAPTURES the pointer**:
while an arrow is held or the thumb dragged, sub-cell hand tremor must
not retarget hover onto whatever sits beside the 1-cell bar — and
terminals differ on whether mid-press motion arrives as Drag or plain
Moved, so BOTH honor the capture. Hover resumes on release. A host that
hands the pointer to a hosted page keeps it from that page while
`Surface::holding_bar`, as while a drag region grips (below), so the
release comes back to the bar wherever the hand lets go.
`scroll_list` sizes the thumb by the bar's rows, one per list row;
`scroll_items` sizes it by items, for a list whose items take more than
one row each (the Log tail's wrapped lines).
**The phantom-release dialect** (Apple Terminal, probed 470.2): a press
reports as an INSTANT click pair, motion-while-held arrives as plain
Moved, and the physical release emits a SECOND click pair at wherever
the hand ended — holds are invisible, so hold-repeat and thumb-drag
cannot exist there (endcap steps and track jumps still work). A release
within 150ms of arming downgrades the capture to a SOFT one: hover
stays pinned within 2 cells of the press until the pointer genuinely
travels away or a real press lands, and an off-bar press inside that
radius is swallowed as the release re-click. Honest terminals release
late and never enter the soft path. In Apple Terminal itself the
re-click — after a bar press as after any click — is the release
echo's, swallowed whole before the bar sees it (the behavioral rule
below), so there an endcap click steps once and a press beside the bar
after the echo is a real one; the soft capture keeps its hover pin and
its end on travel or a real press either way. A page the GUI hosts (an
Admin room, the Stats page, the MP3 Player page) sees no echo either —
the GUI's surface took it — but its own surface is never told, so after
a click on one of its bars an off-bar press inside the radius is still
swallowed as the re-click, as it was before the echo filter. Empty state:
**Every added folder is validated LOCALLY, on the worker** (a stat can
hang on a dead mount): exists / is a folder / readable, plus
canonicalization for truth-telling — another SPELLING of a chosen
folder (trailing slash, symlink, case) is removed with a note, and a
folder INSIDE another choice is marked (the server would scan it
twice). Problems paint the row's path GOLD with a tooltip saying why
and a one-time note — advisory only: warnings never block Continue,
the server has final say at commit.
**Selection follows the list-cursor law above**: no row is selected by
default and mouse actions never need one — every row action is directly
clickable (the name chip, the [X]); ↑/↓ pick the cursor up, Esc stows
it. A fresh add scrolls its row into view but does not select it.
**The tips line names only what works right now**: no rows → just the
add actions; rows with the cursor stowed → how to pick it up, plus
continue; a row under the cursor → the full set.

### Log tail
A server's log, read as it grows: one header row, then the lines, the
newest at the bottom. The header is the follow state as the state line's
word — `•` and `following` in Green BOLD while the view rides the newest
line, `• paused` DarkGray once it is scrolled up (the word a target that
resumes) — then its controls (below), with what the layout's own key
does here dim at the row's right while keyboard hints are on. It shows
EVERY line the server holds, whatever its level — http, verbose, debug
and silly beside info, warn and error — and has no level filter. A line
is the local time `HH:MM:SS` DarkGray, two cells, then the whole
message, never cut: each of its lines wrapped by words in cells at the
log's width less the clock's ten (a line's indentation kept on its first
row, a word wider than a row broken at the row's last cell, a blank line
between two kept), the rows after the first set in ten cells with no
clock. Every level but two reads in the text colour on every row of the
line (nothing is dimmed), warn Yellow, error the danger red. The view
scrolls by lines, the bottom line whole and the top one showing its last
rows; a line taller than the view goes by rows, and the top of the log
shows the oldest line from its clock. Scrolling up pauses and holds the
view still while lines arrive under it; End, `f`, a click on the paused
word or scrolling back to the bottom resume. **The scroll bar**: the
Table's bar (above) on the log's last column beside the lines' rows,
only while the lines do not all fit whole at the log's width — two lines
or more, and three rows or more for its arrows and a track — and the
lines wrap a cell narrower beside it. It counts LINES, not rows
(`scroll_items`): counting rows would wrap the whole ring every frame,
so the thumb stands where the oldest line shown from its clock stands
among all the lines, its length the share the view shows whole — at the
bottom while following, at the top at the top of the log. Its endcaps
are ↑ and ↓ (hold-repeat as ever), a track press moves the bottom line
to its place (the first track cell the top of the log, the last
following) and arms the thumb's drag, and the wheel is the wheel. With
nothing to show, one DarkGray sentence (waiting, the ring off, no lines
yet), or the failure in Yellow. Polling is the log's own thread, never
two requests at once, slower after a failure and stopped on a refusal.
**The highlight**: a press-drag across the lines (a drag region, below,
never over the bar's column) highlights whole lines from the press's
line to the pointer's (any row of a wrapped line is that line), every
row of each filled across the lines' width in the selection colours (bg
ACCENT fg ON-ACCENT, its level colour set aside), held by the lines'
sequence numbers so arrivals never move it; a drag past either end stops
at the last line drawn, and a plain click or Esc clears it. It is text
to copy, NOT the list cursor below: no row verb reads it and no key
moves it, so the list-cursor law ("the pointer never highlights a row")
stands. `y` copies the highlight, or every line shown, through the kit's
clipboard (the behavioral rule below). **The header's controls**: after
the follow state, ` · copy` and ` · download` as text buttons, each
drawn whole or not at all, the first that does not fit ending the row,
and the dim key hint at the right gives way before them; while a
download runs its word is the busy word (`downloading…` fg LightBlue, no
click). First consumer: the GUI's Admin tab
(docs/ux-contracts/admin-screen.md, `src/gui/server_log.rs`).

### Drag region
A press-drag that means something other than moving a thumb — marking a
run of log lines — registers a drag region over its rows each frame
(`Surface::drag_region`), told the press, every move while the button is
held and the release, wherever each lands. It CAPTURES the pointer as a
thumb drag does: hover stays put and nothing else takes the release, so
a host that routes events to a hosted room skips it while
`Surface::gripping` holds. It is transparent to clicks — a click under it
still answers — and a click registered AFTER it over the press's cell (an
overlay, a modal's catcher) takes the press instead. A region never
enters the phantom-release soft capture, so in Apple Terminal, whose
press is an instant click pair, a press is a plain click (its release's
echo swallowed, behavioral rules) and no drag begins. The host keeps a grip honest: after `Surface::release_at` it
runs `Surface::motion` at the release's cell, so the control under it
lights at once; a press arriving while a grip stands means the terminal
lost the release (some drop it when the focus leaves mid-drag), so the
grip is released at that cell first and the press then goes on as any
press; and a grip whose region the last frame did not draw (its screen
left, its pane hidden) is let go before the next event is read.

### Modal
Centered, `Clear` beneath (no scrim — terminals have no alpha; the
border carries the weight). A letter two cells wide that reaches in under
its left side goes too, for a terminal draws nothing in a wide letter's
second cell and the side had a hole there (`kit::blank`, which every
window, list, band and tooltip starts with).
Border = intent: LightBlue neutral, Yellow
warning. First line: BOLD title in the intent color. Buttons bottom-right
(1-row; the safe choice fg LightBlue BOLD). Esc always dismisses.
**A modal makes the screen beneath INERT**: background clicks hit
nothing, background hover and tooltips sleep, the hand cursor follows
only the modal's own controls — the base draw sees no pointer and its
rect registries are dropped before the modal draws (the first tooltip
registered under the pointer is the one that ripens, so a base layer's
left standing wins over the modal's own). The GUI's hand follows what a
click would press: a modal's `Guard` over the screen is no control.
The track-actions sheet keeps this law in every room since 2026-11-20
(docs/ux-contracts/track-actions.md clause 9); before, the GUI blanked
the pointer only under the Discover room's modals, the mood filter and
the Keep a copy and Add YouTube windows. Since 2026-12-09 every GUI
modal that dims the window keeps it on every screen, in either face
(docs/ux-contracts/library-shell.md clause 19): the screen beneath draws
with no pointer, and the tooltips it registered are dropped
(`Surface::drop_tips`) before the modals draw, so only a modal's own
ripen.
**A modal in the desktop window** lies on one scrim over the whole
window, the strip and the bar included (`studio::SCRIM`, painted by the
chrome's pass in `gui/chrome.rs`, 2026-12-09;
docs/ux-contracts/library-shell.md clause 18), cut round the modal and
what stacks on it: a layer over it, a list hung from its row, its own
tooltip, the quit's gate. The scrim is paint alone: a press on it is
the modal's to answer, as its catcher answers in cells. A layer over a
modal lays no scrim of its own. A Dropdown, a list that hangs from a
control, the chrome's popups and the quit's gate lay none: the window
beneath them stays at rest. A page's modal (Admin, the MP3 tab, the
wizard) keeps the page's `Dialog`, its scrim over its room alone, and lays
none while a modal that dims the window is up over it. The page's open
field rests under any modal of the window's: the resting edge, no caret, a
long value as far along as it was (`studio::Input::away`, 2026-12-22).
**The track sheet and its layers** stand in the Studio kit's window on
the chrome (`studio::Window`, 2026-12-09;
docs/ux-contracts/library-shell.md clauses 20–25): centred on the whole
window with 16 points kept on every side, or held under a row
(`Window::held`), its edges on whole pixels. `lay` lays its catcher over
the whole window first, which reports a press off the window for the
modal to answer, with the hand where that closes it; then its frame,
which takes a press and does nothing, with no hand; then its ground
(`window_ground`: the lifted shadow, the panel's fill and a hairline in
the strong edge, which the pages' modal window draws too). `close` is its
cross on the title's row and `window_title` its title. Its controls
sense through the face's `Gate`, and their presses act after the draw. A
window that opens under a still pointer lights what comes up under it
with no move of the hand: egui's first pass of a new area only sizes it,
so the face owes the next pass at once (`sized_unseen`).
Dismissable pickers (path entry, the server browser) carry a `[X]`
close on the title row, right edge: DIM, hover BRIGHT + BOLD —
dismissal is neutral; red stays reserved for the destructive row
remove. Its tooltip names the keyboard path ("Close — Esc"); the GUI's
names it only while key hints are on (`tip_keyed`), as every GUI
tooltip's key tail. Warning
gates (the public-mode modal) get NO `[X]` — they force an explicit
choice. The key that asks never says yes: it goes on arriving while it is
held, so that the yes of a removal is `y`, and a warning that the same press
answers (a password over plain http) takes none until it has stood for 1.2 s, counted anew from each
that comes sooner. The desktop window hands on a held Enter once (2026-12-22); to a terminal a repeat
is a press, so there one still answers where the system waits longer than that before it. A gate may
name its safe
choice for what it keeps rather than "Cancel" (the MP3 Player page's "◂ Keep v0.8.0"); it is still first and
still the modal primary.
A modal may instead carry **its title on its top border** (TEXT BOLD,
`╭─ Keep a copy ───╮`, no title row) and **its way out on its bottom
border** — DIM "Esc close" right-aligned, a text button (hover BRIGHT +
BOLD, a click closes), "Esc close · the copy keeps going" where closing
leaves work running — and then no `[X]` (the Discover room's Keep a
copy, discovery-page clause 106). **A room's modal** centres in the
room, not the frame, while the room has its width and four cells more,
and first clears the room's whole width on its own rows — **the band**:
`kit::blank`, registered as the overlay footprint and as the inert
`Guard`, the covers it touches falling to the mosaic (Over pixels, below)
and then cleared — so nothing of the room shows beside it, while the
rows above and below stay drawn. Not a scrim and not a dim: the kit's
own `Clear`, wider (Keep a copy and Copies, clauses 106 and 117; a
narrower room's modal centres over the frame as before), though in the
desktop window the scrim dims the band's blank ground with the window
round it, the frame alone bright (`Surface::overlay_banded`,
2026-12-09). Its bottom never covers the player bar; it rises toward
row 1 only when it must.
A modal whose height varies (the suggestion list) anchors as if always
at full height: title and input hold one spot, the list grows DOWNWARD.
**Keyboard stops** in a modal of radios, checkboxes and 1-row buttons
(the Discover room's Where copies land, discovery-page clause 143): a
radio's or a checkbox's label wears ACCENT BOLD under the hand (the
chosen radio's label BOLD, its `(•)` OK), a `[ button ]` the selection
slab. **A choosing modal with one way forward** (Keep a copy, clause
106) has **no hand and no slab**: ↑ ↓ move the chosen radio itself,
clamped — the chosen `(•)` LightBlue and its label BOLD are the
keyboard's place — a checkbox under the last radio its fourth stop
(Radio group); **Enter always presses the one primary**, which may go
off while its press is out; every other control is a key word (Key
word); Space does nothing. On the legacy console both frames are
`+ - |`, a border's title and way out on it.
**The mood filter modal** (library-rooms clause 32, discovery-page clause
33) carries its title on its top border with **no** way out on its bottom
border and no `[X]`: `[ Done ]` is the way out, and Esc, Enter and its own
key `o` apply as Done — the draft law of discovery-page clause 13, so
closing never loses a choice. Its **keyboard stops stand on a grid**: ↑ ↓
keep the column (clamped to a row's last stop), ← → walk the row, Tab and
Shift-Tab walk the reading order and wrap. Opened by a click it **stows
the hand**: the first walking key, or Space, only shows it, and a click on
a stop presses it and stows the hand there (the list-cursor law); opened
by its key, the hand is up. The foot's text button `clear` (DIM) wears
ACCENT BOLD under the hand, as a radio's label does, and `[ Done ]` the
slab; where the hand and the pointer meet, the hand wins.
**A list in a modal** (the Discover room's Copies, discovery-page clause
117): the kit table under the title — its DIM header and rule never
scroll — items of one or two rows (the held one's slab across all of
them, plain — its action too, never bold), a `ListView` counted in items, the kit's bar (`scroll_items`) on
the modal's right border; the footer row's text buttons bottom-right (a
quiet one DIM, Try again ACCENT; hover BRIGHT + BOLD) and a one-off note
bottom-left. Its height follows its rows up to a cap, anchored as if at
the cap so the top holds.
**Over pixels**: on a screen that draws real pixels (the queue's, the
wall's and the Discover strip's covers), every overlay — a modal frame (`modal_frame_on`), the
header dropdown, the tooltip — registers its footprint with the surface
(`Surface::overlay`), and a cover the footprint touched LAST frame draws
as the ▀-mosaic for that frame. The terminal writer skips a picture's
cells, so the overlay's edge and the frame after it leaves need plain
cells to repaint; a cover no overlay touches never blurs, and one frame
behind on the way in costs nothing because `Clear` resets what it covers.

### Tooltip
A dwell of ~500ms on a tip target shows a floating box: a miniature of
the neutral modal — `Clear` + ground repaint beneath, Rounded border
DarkGray, 1-cell inline padding, text default fg, wrapped at 40 cells —
words wider than the wrap (file paths) hard-break at the character
level rather than clipping. The kit never caps line count; a caller
with a policy (the path tip carries at most three lines behind its
leading `…`) pre-fits its text.
**Anchored to the TARGET, never the pointer**: centered under the
target's rect (above it when below would leave the frame), pulled inside
at the edges — one fixed spot however the pointer roams within the
target, so the box never jitters (and never repaints while it rests).
A box-drawing caret merged into the connecting border points at the
target's center: `┴` on the top border when the box hangs below the
target (`╭───┴───╮`), `┬` on the bottom border when it floats above
(`╰───┬───╯`) — one cell, DIM like the border, clamped off the corners,
tracking the target center even when the box is pulled sideways.
Hides the instant the pointer leaves and on any keypress, and with the
next frame where the page turns and its target goes from under a pointer
at rest; where another target slides into that very place, the next frame
says its words *(2026-12-22: a terminal draws only what has changed, and
kept each of these tooltips up for as much as a second)*. A modal
drops the base screen's tips with the rest of its rects — but the
modal's own controls may carry tips (the close control's "Close — Esc"). Tip targets are a per-frame rect registry parallel to the click
registry — a tip rect need not be clickable (the disabled-button
exception), and a clickable need not have a tip. Rules: tooltips are
mouse-only enhancement, so nothing may live ONLY in a tooltip (the tips
line and on-screen copy stay canonical); never tooltip the self-evident;
disabled controls' tips say WHY they're disabled. Harness note: the text
reaches the pty as per-word runs (the diff renderer skips unchanged
space cells) — e2e syncs must match word by word, not the whole phrase.
**A tooltip egui draws is words alone**, with no glyph (the owner's ruling
7 of 2026-12-01): a copy's mark says "kept" on the rows egui draws in the
desktop window, and "✓ kept" in every room the cells draw, the ones in that
window among them (`keep::mark_said`, `keep::mark_word`, 2026-12-22). A
part of a row with a tooltip and no press of its own, as that mark, senses
the pointer over it and nothing else (`Gate::sense_hover`), so the row
under it lights and takes the press.

### Status, progress, notes
One status line above the keyboard tips. Busy: fg LightBlue,
present-progressive with `…`. Errors: fg Yellow, `! <what failed>: <the
server's words>` (Warnings, below) — never a bare code. All server calls
run on the worker thread; the busy line must be on screen the frame
BEFORE the call.

**The scan widget is THREE lines**: the step (default fg — `Scanning
media`, `Generating waveforms`, `Library scan complete.`), the bar (ten
cells, `▰` Green filled / `▱` DarkGray, the percentage beside it in
DarkGray; all-dim cells when the step carries no estimate — never a fake
0%), and the DarkGray detail counts (`210 of 300, more queued`). It
narrates the file scan, then each enrichment pass from
`/api/v1/scan/status`, and "complete" means everything is idle.

**Keep a copy's progress is TWO lines** (discovery-page clause 109): the
headline — the state word BOLD (`Copying`, `Waiting for a free slot`,
`Stopping…`), then ` · ` DarkGray and the server's step in default fg
(`song 2 of 3 · Late Train Verse`) — and the bar, its percentage in
**default fg**, not DarkGray (the window's one live number); queued, ten
`▱` and DarkGray `starts on its own`; no counts line (the step already
counts), and the same never-a-fake-0% rule.

### Warnings
**A warning leads with `! `**, in every room and in either face (the
owner's ruling 6 of 2026-12-01; everywhere since 2026-12-22): a sentence
or a phrase that stands as a line of its own, or opens one, in the GOLD
because something failed, was refused, is missing or needs care. The mark
is in the words' colour and their face.
- **The code puts it on, as it draws.** What is kept (a room's note, a
  form's error, the App's message) and the words in `locales/` never have
  it (`no_language_file_holds_a_warnings_mark` reads the files), and
  where there are no words there is no mark.
- **One mark a warning, not one a row.** The rows after the first stand
  in under the words, and the mark's room is part of the line's: words
  are cut, and measured for a cut, with it on. The MP3 Player cards' value
  rows alone wrap in cells with no hang.
- **In cells** `kit::warned` leads one row, `kit::warned_rows` wraps the
  words whole and leads them, `kit::hung` leads rows wrapped already. They
  are rows to draw as they are: ratatui's `Wrap` with `trim` eats the
  blanks they hang by.
- **In the desktop window** `studio::Para::warned` is a warning's
  paragraph, `Para::led_by_warning` leads one built another way, and
  `Para::warned_listed` one in a list whose others have a `+`; a line set
  as text takes `kit::warned`, and `studio::bang` types the mark alone
  where it has a column of its own (a form's verdict, an MP3 Player
  card's line).
- **A cut warning's tooltip has none**: it says the words alone. A copy's
  state keeps its mark in the tooltips the cells draw ("! failed"; Tooltip,
  above).
- **Gold with no `! `**: what has a mark already, a copy's drawn `!` or a
  failure's `✗` (on the MP3 Player's cards in the window the kit's LED, as
  before), and the reason under such a line; a gate's title; the sentences
  of the four Admin questions that are gold from end to end (Discovery,
  Federation, Torrents, Backups), until they are drawn anew, and a state
  behind its lit dot, both the owner's answers of 2026-12-21; a chip, a
  table's cell, a tab's or a button's label, a word inside a line of
  another colour, a value as it is typed; a log's rows, coloured by their
  level; what is only busy; Stats' "no plays yet", where nothing is
  wrong; and what is gold for its own sake, the stars and the playback.

### Band
**A band is one row that stands in for a room's verbs line while
something the room started is playing** — the Peer recs room's 30 s
preview (docs/ux-contracts/peer-recommendations.md §1.8). It holds,
left to right: the toggle in a 2-cell slot (`▮▮` ACCENT BOLD playing, `▸`
ACCENT BOLD paused, `◌` GOLD busy); `▸▸` DarkGray, the next one; the
title in default fg, ` · ` and the artist DarkGray; then, ending at the
room's last cell, a 10-cell bar (`▰` Green played, `▱` DarkGray to come),
the source's attribution verbatim — DarkGray, never underlined, a text
button that opens its link only when it is https — a bracketed `[ get
it ]` (the kit's `[ Words ]`, DarkGray at rest like `[X]`), and `[X]`,
which ends what plays; both brackets are BRIGHT + BOLD under the
pointer. Before the source answers, no bar and no attribution. **Fit:**
the text clips with `bar::clip` and ends 2 cells before the cluster; when
fewer than 4 of the artist's cells would show, ` · artist` drops whole;
when the text would get fewer than 16 cells the parts drop in this
order — the bar, the `[ get it ]`, the text down to 8 cells, then `▸▸` —
and the attribution and `[X]` never drop (the source must stay named
while it plays). A legacy console draws `||`, `>>`, `~` and the bar as
the words `NN%`. The band leaves when the playing ends, and the verbs
line comes back.

## Screen chrome

Top: content starts at the top (no app header); a `N / 4` step counter
fg DarkGray sits top-right.

Bottom, in order: the status/note line · the keyboard tips (one DarkGray
line, LEFT side) · the **gold rule** (`─` × width, fg Yellow — the one
rule; screens have no top rule) · the **bottom bar** (3 rows): the scan
widget on the left (empty until a scan is actually running), the screen's
forward action as a tall primary on the right.

**The GUI player's top bar**: four tabs at the left — Library, Stats,
Admin, MP3 Player — worn as the kit's tab slab for the screen that is up
and dim text for the others (Now Playing, on `0`, has no tab and lights
none while it is up), the Visualizer item after them, and the session's
server label with `[+]` at the right. The label never covers the strip —
drawn over a tab it would take its clicks — so it starts at least a blank
cell past the Visualizer item, cut short with the kit's mark (its menu
mark kept) where it would not; at the 100-column floor a local server's
label stands whole in every locale. While the MP3 Player tab's page
writes, the strip is inert: no tab lights or answers a click. The
Library is the nav column and its rooms — Files and Search at the top, the
LIBRARY group (Albums, Artists, Genres, Recent, Rated, Playlists, Last
played, Most played), then a TOOLS group (Auto DJ, whose row wears a `•`
in the ok colour while the DJ is armed, the capability-gated Sonic path,
Discover on row 17, gated by the server's `discoveryTaste` —
docs/ux-contracts/discovery-page.md — the gated Peer recs on 18 since
2026-11-20, docs/ux-contracts/peer-recommendations.md — then Add torrent
and the gated Add YouTube, on 18 and 19, or 19 and 20 under Peer recs,
docs/ux-contracts/add-torrent.md and add-from-youtube.md), Settings on
the column's last row; eighteen rows since 2026-11-09 with every room
(nineteen with Peer recs), the TOOLS group packing the rooms it shows (a
hidden tool leaves no blank line) — where Settings would meet the last of
them the rooms rise only as far as they must, into the blank under
Search, then over the TOOLS heading, then over the LIBRARY heading
(library-rooms clause 37), and, with all six tools at 100×24 with the
key hints on, into row 1, Files and Search with them (the fourth step,
2026-11-20) — so no room is ever on Settings' row. Now Playing is the TUI's full-screen view,
whole — the facts column with the cover beneath, the tabbed panel, the
mirrored waveform band — with prev · play · next in the bar's frames
under the cover (docs/ux-contracts/now-playing.md, `src/gui/now.rs`);
the queue panel stands under the Library only, and the bar under the
Library and Admin.

**The hallway** (the GUI's Admin tab, the "Admin GUI Hybrid" canvas): a
nav column of rooms that are each a whole page, in the Library column's
look — DarkGray UPPERCASE groups at x 1 (SERVER, NETWORK, WATCH), the
rooms at x 3, the open one `▸ label` at x 1 in the accent BOLD, the
others dim and BRIGHT + BOLD under the pointer — with its rule at x 16,
DarkGray, turning the accent while the focus is in the room beside it.
The keyboard cursor wears the slab across the column only while the
column has the focus: the hallway, the room and a docked log are three
focus targets on Tab and BackTab, and the footer names the keys of the
one that holds it. A row may carry a dim count after its label (` · 12
new`), which yields its cells first.

**Hosted rooms.** A page built as its own command (an admin room, the
stats page, the MP3 player's firmware page) can be hosted inside another
screen's area. The room draws
its body and its note row and nothing else: no header (the host's bar
names the server), no tips row (the host's footer carries the room's
hint, and the room's base hint must say what its keys do THERE — Esc
back, not q quit), its first row blank for the host, its beta chip at
the right of the body's first row. It never prints the resize line;
below its minimum it draws what fits. Its modals centre in its area,
not the window (`modal_rect` honours the area's origin). The host
blanks anything the room drew outside its area before drawing its own
parts — the spill guard — so a tall form cannot land on the bar. What
the host may take from a focused room is set by the room's claim:
everything is the room's while a modal or a text field is open; Tab is
the room's where Tab means something to it; otherwise the host takes
Tab, BackTab and its one layout key. The host never takes a digit, `q`
or Esc from a room — those are the room's flags, tabs and way back. A
hosted room's focused field draws through `kit::field_display`, which
notes the caret's cell on the room's surface and draws the surface's
composition before the caret; the host hands its own composition down
before the room draws and lifts the room's caret onto its own surface
after, so to a shell with a paste and an input method of its own (the
GUI's window) the room's field is its field.

**The GUI player's bar** (the "Player bar options" canvas, A′; `src/gui/bar.rs`):
five rows at the bottom, the tips line under them only while keyboard hints
are on. The gold rule is the seek bar (times at its ends, the played part
gold). Beneath it, three rows of compact tall frames: auto-dj a few
columns in from the left edge in its state colour — a **split button**
since 2026-11-10, one rounded frame with a rule between its halves
(`│ auto-dj │ ▴ │`): the word is the toggle, the chevron opens **quick
config**, a 42-cell popover standing on the bar from the rule's column
(the DJ's server, sonic with its match and the Seeds door — its anchor
before 2026-11-17 — Smart filters, and a door to the room; a choice there
applies at once), `▾` while it is up — then ONE group centred
in the span before
the card — repeat, prev, play, next, shuffle: prev and next rounded in
the text colour BOLD, play THICK in GOLD (`tall_frame_bordered`, the seek
rule's colour on the one primary action), the toggles rounded in their
state colours. The bottom row holds the volume group at the left,
the screen's note after it, and the card's
last line. An armed pick (a sonic endpoint, the DJ's opening song, a
song for one of Auto DJ's seed lists) is a mode, not news: its banner is
a row above the room in the accent, BOLD, with `[X]` at its right, and the room stands one row lower while it lasts
(2026-09-23; the bar's note row carried it before). The card, at the right edge, is an eight-by-four cover with
four lines beside it: title, artist · year, the spec line, the stars with
key and tempo; a right click (or `m`) opens the track's sheet, the
chevron folds the queue.

**The Done page owns its frame**: no horizontal gold rule, no bottom
bar — a full-height VERTICAL gold rule divides its two left-anchored
columns, the note and key hints sit at the bottom edge, and the scan
widget lives in the right column. Every other screen keeps the full
chrome.

**Toggle cards wear their state** (the extras screen): border Green when
the toggle is on, ACCENT blue when off; the keyboard cursor turns the
border DarkGray — the one grey card in a colored column — and hover
brightens to Cyan as everywhere. The `[✓]`/`[ ]` glyph keeps carrying
the state under cursor and hover.

**Standalone pages.** A wizard screen may double as its own command — the
Done screen is also `mstream-player qr`. Standalone, it sheds the wizard
chrome: no step counter, no scan-progress line, its own heading, Close in
place of Finish, and Esc closes.

**Pictures.** Anything image-shaped — the Quick Connect QR, the mStream
wordmark — draws as real pixels through the player's graphics probe
(`tui::graphics` — kitty, sixel, iTerm2; probed once at startup,
`MSTREAM_NO_GRAPHICS=1` kills it) and scales to the cells it is given.
The wordmark is the webapp's vector logo recolored to this palette (no
official dark variant exists; the brand marks are navy, drawn for light
grounds), embedded with alpha and flattened at load onto the theme
ground — pixel logos draw ONLY on an owned ground (`theme::ground_owned`),
so the flatten color is exactly what sits behind them and sixel's lack of
alpha costs nothing. On an unowned ground, or anywhere pixels don't
exist, the figlet logo (byte-identical to the server's boot banner) is
the rendering, in the same cell band — capability never reflows a screen. The character fallback is fixed-size,
so it draws only when it fits WHOLE — a cropped QR scans as nothing — and
otherwise one dim line says what to do: `(make the window taller — or
press v …)`. The fallback renders NO quiet zone: an inverted code's quiet
zone must be dark, and the page's own empty ground around the block is
already wider than the spec's four modules — layouts hosting a code keep
one blank line above and below.

Apple's Terminal (probed, macOS 26 / 470.2) draws NO pixel protocol — the
kitty query is reflected into the screen as literal text, DA1 has no
sixel bit — and renders sextants/octants as tofu (quadrants work but
don't shrink a QR's height), so the probe skips the query there outright
(`TERM_PROGRAM=Apple_Terminal`, local-only, `MSTREAM_GRAPHICS` overrides).
Every terminal keeps the escape hatch instead: `v` / a "View as a
picture" button writes the code's PNG to the temp dir and hands it to the
OS viewer — the one crisp, scannable QR a pixel-less terminal can offer
(`MSTREAM_NO_OPEN=1` is the harness seam; headless, the note carries the
saved path).

## Language

Every user-facing string renders through `t!()` (rust-i18n; the compile-
time-embedded `locales/*.yml`, English as the source of truth and the
fallback). The set is exactly the mobile app's ten languages — en, de,
es, fr, it, ja, pl, pt, ru, zh — no RTL, so terminal bidi never arises.
English is human-written; the rest are machine translations, and say so
in their own words the moment they are chosen (`lang.machine_note`).

The selector is a chip at the TOP-LEFT of the folders screen (`▾
Deutsch`), the mirror of the step counter: click or `l` opens a kit
modal listing autonyms — arrows + Enter, clicks act directly, the
current language wears the `•`. Boot order: `MSTREAM_SETUP_LANG` (tests
and explicit override) → the system locale's base language → English.

Rules: key BINDINGS never translate (the letters are the interface —
`b browse` becomes `b durchsuchen`); brand terms stay (mStream, Quick
Connect — the mobile app's own convention); server-provided error text
stays verbatim inside translated framing; technical identifiers (vpath
names, `media`) never translate. A locale-completeness test pins every
locale to the English key set, placeholder for placeholder. Kit tips are
owned `String`s so they translate like everything else.

## Behavioral rules

- **Widths are cells, not characters.** ratatui spends a cell per column
  and a CJK glyph takes two; a budget counted in characters halved every
  wide label (`put` cut them, `clip` never marked them). `kit::width` and
  `kit::char_width` measure; `put` writes the whole text and lets the
  buffer's edge clip; `bar::clip` cuts by cells; padding to a column is
  `width` spaces, never `{:<n}`.
- **Headless is first-class.** These screens are reached over SSH
  (docker/npm installs, launcher-less bundles). Every action keeps a key
  binding and a named hint in the tips line — hints compress, never
  disappear. Mouse (click, hover, OSC 22 hand cursor) is enhancement.
  The one room that inverts this is the GUI player: it is the pointer's
  surface, the classic TUI is the keyboard's, so its footer of keys and
  the ` — key` tails on its tooltips are OFF by default and a Settings
  switch (`[gui] key_hints`) brings them back; the keys themselves keep
  working either way (`Surface::tip_keyed`).
- **The pointer contract (OSC 22).** Announce the DEFAULT arrow once at
  startup (terminals keep their text beam until an app says otherwise),
  switch to the hand over clickables, emit only on state changes, and
  reset with the empty name on exit so the shell gets the terminal's own
  pointer back. Emit both name families back to back — X cursor names
  (`left_ptr`/`hand2`) then CSS names (`default`/`pointer`) — so every
  dialect lands on the same shape; unknown names are ignored. Honored by
  xterm (where OSC 22 originates), kitty (whose pointer-shapes spec names
  the CSS shapes), Ghostty and foot. NEITHER macOS terminal implements it
  — Apple Terminal 470.2 and iTerm2 3.6.11 both probed silent on every
  query dialect, and their I-beams persist even under mouse reporting —
  so their pointers cannot be changed by any escape, which is why the
  pointer is enhancement, never signal.
- **Apple Terminal's release echo is swallowed whole.** That terminal
  (probed, 470.2) reports a left press as an INSTANT click pair — the
  press and its release in the same millisecond — the still-held
  button's motion as plain Moved, and the PHYSICAL release as a second
  click pair wherever the hand let go. Taken as it comes, every click
  there is two: a row's `[⋯]` opens the track-actions sheet and the echo
  clicks whatever the sheet drew under the pointer, or closes it; a list
  hung from a click is closed again by the echo's press on its own
  catcher. So every host asks `Surface::swallow_echo` (the kit's
  `EchoFilter`) FIRST about every mouse event — before a hosted page, a
  grip or the surface's own press reads it — and drops the events it
  claims. **The rule**: a left press passes and is watched; its release
  arriving within `PHANTOM_RELEASE` (150ms) makes it an instant pair,
  which now awaits its echo. The next left press is that echo when it
  lands within `SOFT_RADIUS` (2 cells) of the pair at any time, or
  anywhere within `ECHO_WAIT` (2s: a click is held for well under a
  second, so the wait covers a press that wandered off its control or a
  drag the dialect cannot report, and bounds what a lost echo can cost
  to the one click it mistakes for it); that press and the release after
  it are swallowed, whole, whatever they land on — a sheet, a list, a
  modal opened by the click. A press far away after the wait is real.
  After the echo the next pair is real again: two quick clicks are pair,
  echo, pair, echo, and each acts once. A press whose release came late
  awaits nothing; moves, the wheel and the other buttons are never
  claimed. **The gate**: only Apple Terminal — `TERM_PROGRAM=
  Apple_Terminal` (the launcher log's `apple-terminal` host,
  `instance::host_from_env`), read once by `kit::apple_dialect` and set
  on the surface by each TERMINAL shell (`Surface::set_echo_dialect`):
  the GUI player, the admin hub and its pages, the setup wizard and the
  classic TUI's loop (its own `EchoFilter`, for the one click it takes,
  the seek bar). A native window never sets it, whatever terminal
  started it, and nor does a page the GUI hosts (the GUI's own surface
  already swallowed the echo). Every other terminal is untouched: a
  trackpad tap in iTerm2 or Ghostty can be a near-instant pair with NO
  echo, and a second click or a double click after it is real. ssh does
  not forward `TERM_PROGRAM` and a multiplexer writes its own name over
  it, so Terminal.app behind tmux or ssh still clicks twice — the known
  gap.
- **The UI never blocks.** Network calls and native dialogs run on a
  worker thread; results fold back between draws (see `src/setup/mod.rs`,
  the Job/Done pattern).
- Native pickers: osascript `choose folder` on macOS (an in-process
  NSOpenPanel never fronts from a terminal process), rfd on Windows,
  ashpd (default-features off) on Linux, with the in-TUI LOCAL browser
  as the universal fallback (same filesystem as the picker).
- **The clipboard is the kit's.** Every copy goes through
  `kit::clipboard::copy`, never an escape written by hand, and the route
  follows where the player runs. In the desktop window: the system
  pasteboard (arboard), then the platform's tool — never OSC 52, which a
  window launched from a shell would write into that shell. In a
  terminal over SSH (`SSH_CONNECTION`, `SSH_CLIENT` or `SSH_TTY` set):
  OSC 52 alone, because the far machine's clipboard is not the user's.
  In a local terminal: the pasteboard where the build links one (the
  desktop flavour), then the tool, then OSC 52. The tools are `pbcopy`
  (given a UTF-8 locale), `clip.exe` (fed UTF-16), and `wl-copy` under
  Wayland or `xclip` then `xsel` under X11; a tool that exits non-zero or
  takes more than a second is passed over, and text over 1 MiB never goes
  as OSC 52. The answer is one of three, and the caller's note says
  which: **Clipboard** (it is there), **Terminal** (handed over as OSC 52,
  which Apple Terminal ignores and iTerm2 gates behind a setting, so the
  note says "if it allows it"), **Failed** (nothing took it; the note
  offers another way out). Tests never reach the system clipboard: under
  test `copy` answers from a per-thread catcher. One logged exception: the
  Peer recs room notes a bare `Copied` for Terminal too, and `Couldn't
  copy` for Failed, both DarkGray, because its design keeps to the fewest
  words (docs/ux-contracts/peer-recommendations.md §1.6.4, D20).
