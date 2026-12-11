# Whittier identity collision (#6517)

Checked December 11, 2026. This repair is manual-only, stacked after V20.
No production changes were performed during investigation.

## Positive and negative evidence

- Dark Horse identifies *Old Man Whittier* as a new self-contained story following
  Hellboy's earlier experience in *The Whittier Legacy*. It credits Gabriel
  Hernández Walta and dates release June 29, 2022:
  https://digital.darkhorse.com/books/c88db549e62f4166bee7e0c47dd1a443/hellboy-and-the-bprd-old-man-whittier
- Mignola's primary interview identifies *The Whittier Legacy* as an eight-page
  USA Today story he drew:
  https://www.bldgblog.com/2011/02/ruin-space-and-shadow-an-interview-with-mike-mignola/
- Cached ComicVine 934763 is issue #1 of volume 143914, *Old Man Whittier*.
  Production claims 16114 (local read issue 99851/thread16752) and 1036856
  (unread issue117674/thread18997) both confirm external identity22569.
  Both local issues link global issue3347. Thread global links are null.
- No separate Legacy identity was found in the existing external-identity cache
  or targeted public ComicVine searches. This is not proof that none exists.
- ComicVine 679847 is a 368-page collection, *The Complete Short Stories* #2,
  containing Legacy among many stories. It is NOT a standalone replacement:
  https://comicvine.gamespot.com/hellboy-the-complete-short-stories-2-volume-2/4000-679847/

## Bounded correction

V21 rejects only the incorrect active claim on local issue99851, retaining its
original evidence and provider record, and nulls that issue's global link.
The shared global identity and Old Man Whittier's mapping remain unchanged.
No replacement is invented. No thread movement, read-status transfer, event,
rating, CBL position, or duplicate deletion occurs. This deliberately leaves
Legacy without a confirmed provider identity pending verified evidence.

## Spirit remains separate

Local issue1120514 (#447) has CV458115 (*Christmas Spirit of 1948*) in volume75263,
*The Essential Spirit Collection*. Local1120513 (#496) has confirmed CV458122
(*The Embezzler (a.k.a. Quadrant J. Stet)*) in the same volume, plus CV913424
(*The Embezler*) in original *The Spirit* volume36486. These may be individual
story digital reissues, rather than oversized collections. A collection title
alone is insufficient evidence to reject them. Neither is changed by V21.
