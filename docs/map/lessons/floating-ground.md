---
type: lesson
universe: live
status: verified
verified: 2026-12-29
revision: main
kinds: [visual]
applies: [mac/src/meeting.rs, mac/src/hover.rs]
regression: mac/src/meeting.rs
test: is_read_over_a_white_page_and_over_a_black_one
---

# Give a floating window its own ground and its own mask

Reviewed: cdab1e34dc22b163
Sources: `mac/src/hover.rs`, `mac/src/meeting.rs`

## Mistake

The blur of macOS looks dark enough while the app behind it is dark. Over a white page it turns mid-grey, and light grey words on it cannot be read. Rounding the layer of the blur looks right on dark as well. The blur and the shadow of the window are made outside of that layer, so over a white page square corners stand out behind the round ones.

## Correction

[GROUND](../../../mac/src/meeting.rs#L50) lies between the blur and the words, dense enough for plain white behind it. [round](../../../mac/src/meeting.rs#L420) sets a mask picture on the blur besides the radius of the layer. The blur lies in the content view of the window and is not that view itself. As the content view it gives its mask to the window too, and on macOS 26.5 AppKit raised an exception over that in `_createCornerMaskFromCornerMaskImage` and ended the program. Whoever changes the size or the radius makes the shadow anew. A light window has its own light ground.

## Verification

Run `cargo test --locked -p email-mac is_read_over_a_white_page_and_over_a_black_one` on a Mac. The [regression](../../../mac/src/meeting.rs#L722) counts the contrast of each colour on the card over white, grey and black. The corners and the blur itself can only be seen on a Mac, over a white window and a dark one.
