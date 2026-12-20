# Dice cover sharpness and bounded fallback (#7087)

This evidence was captured from isolated browser fixtures. No signed-in production
Roll, reader records, Vercel settings, or database were changed.

## Same issue when the hero file is absent

The public ComicVine asset `7/72524/5331596-5980831526-RCO00.jpg` returned HTTP 404
for `scale_large` and 200 for `scale_medium` (580 × 960). Captured provider bytes and
status were replayed locally, without claiming live network timing. Two other
provider samples had 929 × 1280 and 1028 × 1280 hero art.

![The same settled d10 face in Firefox, before and after the bounded retry](d10-provider-fallback.jpg)

| Renderer and viewport | Before | After |
| --- | --- | --- |
| Firefox projected layer, 1440 × 900 DPR 1 | Winning image absent after 404 | Same face, 580 × 960 source at 206 × 261 CSS px |
| Firefox projected layer, 390 × 844 DPR 2 | Winning image absent after 404 | Same face, 580 × 960 source at 131 × 166 CSS px |
| Chromium WebGL, 1440 × 900 | Hero URL rejected | Same face via exactly one medium request, only the winner high priority |
| Firefox non-WebGL fallback, desktop and mobile | Hero URL rejected | Same medium image, only one bounded retry |

The local Firefox build had no WebGL context. Its actual CSS projection code
was exercised with real fixed geometry and sampled poses; the mounted dice
component independently exercised the Firefox fallback and Chromium WebGL.

In the Firefox replay the first page load reached complete art in 1184 ms
desktop / 458 ms mobile. Re-setting the faces in the same page settled in
9 ms / 15 ms. These are single local runs with routed bytes, not representative
CDN/HTTP cache benchmarks. Advancing the sample pose issued zero requests.
Browser caching controls remount traffic; the application cache only remembers
the exact loaded art for the Rate handoff.

## Reference basis comparison

Replayed distinct 900 × 1350 detail fixtures under a real Firefox browser at
128, 512 and 1024 raster bases, with the same basis and matrix denominator in
each run. Compared d6/d10/d20 at 1440 × 900 DPR 1 and 2 and at 390 × 844 DPR 2.
The 128 baseline visibly lost fine texture on d10/d20. 512 and 1024 were
similar at 600px stage size; their projected bounds differed by at most
0.02 CSS px in the sampled settled comparison. At the 900px stage, the
d6 face projected to 521.1 CSS px, larger than the 476.16px inset raster
available at basis 512. Retain this PR's 1024 reference basis for that larger
projection. This is not a claim of source-pixel sufficiency on every DPR.
No face geometry, crop, pose, registration test, or Roll/Rate write changed.
The active PR scan for #6046 found no other open geometry repair.

## Verification boundary

Browser evidence supplements the focused Rust-free frontend test and typecheck
results in the PR. Current-commit required CI, fresh independent review, and actual
production/user-device observation remain separate. No queue-flow test was
disabled to obtain a passing result.
