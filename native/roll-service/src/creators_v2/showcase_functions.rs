//! Session-local helper functions for the creator showcase (#8355).
//!
//! The showcase pushes its eligibility, ranking, cover selection and paging
//! into set-based SQL. Three pure primitives are needed there:
//!
//! - a [`showcase_sha256`] for the seed-stable traversal order (#6867) and
//!   the seeded tie-break of equal-rated issues (#7224), evaluated
//!   in-database because the shuffle order must be computed over every
//!   qualifying creator, and
//! - a [`showcase_manual_creator_id`] that mirrors the Rust
//!   `manual_creator_id` (SHA-256 of the name, hex-digit fold modulo 1e9),
//! - a [`showcase_display_cover_url`] that mirrors `covers::display_cover_url`
//!   (Comic Vine size aliases collapse to the compact display URL).
//!
//! These are created as `TEMP` functions on the request's own transaction,
//! so they never persist: no migration, no catalog object, no evidence. The
//! bodies are plain SQL/plpgsql and were verified byte-for-byte against
//! `sha2`/`hashlib` and against the Rust normalizer for the gamespot URL
//! shape. Every caller pins behavior with DB-backed tests.
//!
//! No pgcrypto: the canonical schema does not install it (the baseline adds
//! pg_trgm only), and an extension migration is out of scope for this
//! request. The SHA-256 below is a single-block message schedule extended
//! over arbitrary input lengths, so it is not tied to one digest size.

/// `CREATE OR REPLACE TEMP FUNCTION` batch for the request transaction.
pub(super) const TEMP_FUNCTIONS_SQL: &str = r#"
CREATE OR REPLACE TEMP FUNCTION showcase_rotr32(x bigint, n int)
RETURNS bigint LANGUAGE sql IMMUTABLE STRICT AS $$
SELECT ((x >> n) | ((x << (32 - n)) & 4294967295)) & 4294967295
$$;
CREATE OR REPLACE TEMP FUNCTION showcase_sha256(msg text)
RETURNS bytea
LANGUAGE sql
IMMUTABLE STRICT
AS $$
WITH RECURSIVE
consts AS (
  SELECT ARRAY[
1116352408, 1899447441, 3049323471, 3921009573, 961987163, 1508970993, 2453635748, 2870763221, 3624381080, 310598401, 607225278, 1426881987, 1925078388, 2162078206, 2614888103, 3248222580, 3835390401, 4022224774, 264347078, 604807628, 770255983, 1249150122, 1555081692, 1996064986, 2554220882, 2821834349, 2952996808, 3210313671, 3336571891, 3584528711, 113926993, 338241895, 666307205, 773529912, 1294757372, 1396182291, 1695183700, 1986661051, 2177026350, 2456956037, 2730485921, 2820302411, 3259730800, 3345764771, 3516065817, 3600352804, 4094571909, 275423344, 430227734, 506948616, 659060556, 883997877, 958139571, 1322822218, 1537002063, 1747873779, 1955562222, 2024104815, 2227730452, 2361852424, 2428436474, 2756734187, 3204031479, 3329325298
  ]::bigint[] AS k,
  ARRAY[1779033703, 3144134277, 1013904242, 2773480762, 1359893119, 2600822924, 528734635, 1541459225]::bigint[] AS h0,
  4294967295::bigint AS mask
),
raw AS (
  SELECT convert_to(msg, 'UTF8') AS m, octet_length(msg)::bigint AS len
),
padded AS (
  SELECT m || '\x80'::bytea
       || decode(repeat('00', (((len + 9 + 63) / 64) * 64 - len - 9)::int), 'hex')
       || int8send(len * 8) AS b,
       (((len + 9 + 63) / 64))::int AS nb
  FROM raw
),
walk_blocks(bi, a, b_, c, d, e, f, g, h) AS (
  SELECT 0, h0[1], h0[2], h0[3], h0[4], h0[5], h0[6], h0[7], h0[8]
  FROM consts
  UNION ALL
  SELECT bi + 1, blk.a_new, blk.b_new, blk.c_new, blk.d_new, blk.e_new, blk.f_new, blk.g_new, blk.h_new
  FROM walk_blocks CROSS JOIN padded pad CROSS JOIN consts
  CROSS JOIN LATERAL (
    WITH RECURSIVE
    words16 AS (
      SELECT array_agg(
        get_byte(pad.b, 4*i + walk_blocks.bi * 64)::bigint*16777216
        + get_byte(pad.b, 4*i + 1 + walk_blocks.bi * 64)::bigint*65536
        + get_byte(pad.b, 4*i + 2 + walk_blocks.bi * 64)::bigint*256
        + get_byte(pad.b, 4*i + 3 + walk_blocks.bi * 64)::bigint
        ORDER BY i) AS w
      FROM generate_series(0, 15) AS i
    ),
    walk_w(i, w) AS (
      SELECT 16, w FROM words16
      UNION ALL
      SELECT i + 1, w || ((w[i - 15]
                     + (showcase_rotr32(w[i - 14], 7) # showcase_rotr32(w[i - 14], 18) # (w[i - 14] >> 3))
                     + w[i - 6]
                     + (showcase_rotr32(w[i - 1], 17) # showcase_rotr32(w[i - 1], 19) # (w[i - 1] >> 10))) & mask)
      FROM walk_w, consts
      WHERE i < 64
    ),
    w64 AS (SELECT w FROM walk_w WHERE i = 64),
    walk_r(t, a, b_, c, d, e, f, g, h) AS (
      SELECT 0, walk_blocks.a, walk_blocks.b_, walk_blocks.c, walk_blocks.d, walk_blocks.e, walk_blocks.f, walk_blocks.g, walk_blocks.h
      UNION ALL
      SELECT
        t + 1,
        (t1 + t2) & mask,
        a,
        b_,
        c,
        (d + t1) & mask,
        e,
        f,
        g
      FROM (
        SELECT
          t, a, b_, c, d, e, f, g, h, k, mask,
          w64.w[t + 1] AS wt
        FROM walk_r t_, w64, consts
        WHERE t < 64
      ) s2,
      LATERAL (
        SELECT
          (s2.h + (showcase_rotr32(s2.e, 6) # showcase_rotr32(s2.e, 11) # showcase_rotr32(s2.e, 25))
           + ((s2.e & s2.f) # ((s2.mask # s2.e) & s2.g))
           + s2.k[s2.t + 1]
           + s2.wt) & s2.mask AS t1
      ) t1_,
      LATERAL (
        SELECT
          (((showcase_rotr32(s2.a, 2) # showcase_rotr32(s2.a, 13) # showcase_rotr32(s2.a, 22))
             + ((s2.a & s2.b_) # (s2.a & s2.c) # (s2.b_ & s2.c))) & s2.mask) AS t2
      ) t2_
    )
    SELECT
      (walk_blocks.a + (SELECT a FROM walk_r WHERE t = 64)) & consts.mask AS a_new,
      (walk_blocks.b_ + (SELECT b_ FROM walk_r WHERE t = 64)) & consts.mask AS b_new,
      (walk_blocks.c + (SELECT c FROM walk_r WHERE t = 64)) & consts.mask AS c_new,
      (walk_blocks.d + (SELECT d FROM walk_r WHERE t = 64)) & consts.mask AS d_new,
      (walk_blocks.e + (SELECT e FROM walk_r WHERE t = 64)) & consts.mask AS e_new,
      (walk_blocks.f + (SELECT f FROM walk_r WHERE t = 64)) & consts.mask AS f_new,
      (walk_blocks.g + (SELECT g FROM walk_r WHERE t = 64)) & consts.mask AS g_new,
      (walk_blocks.h + (SELECT h FROM walk_r WHERE t = 64)) & consts.mask AS h_new
  ) blk
  WHERE walk_blocks.bi < pad.nb
)
SELECT (
  decode(lpad(to_hex(a), 8, '0'), 'hex') ||
  decode(lpad(to_hex(b_), 8, '0'), 'hex') ||
  decode(lpad(to_hex(c), 8, '0'), 'hex') ||
  decode(lpad(to_hex(d), 8, '0'), 'hex') ||
  decode(lpad(to_hex(e), 8, '0'), 'hex') ||
  decode(lpad(to_hex(f), 8, '0'), 'hex') ||
  decode(lpad(to_hex(g), 8, '0'), 'hex') ||
  decode(lpad(to_hex(h), 8, '0'), 'hex')
)
FROM walk_blocks
WHERE bi = (SELECT nb FROM padded)
$$;
-- Manual creator id: MANUAL_CREATOR_ID_BASE + hex-digit fold mod 1e9 (mirrors Rust).
CREATE OR REPLACE TEMP FUNCTION showcase_manual_creator_id(name text)
RETURNS bigint
LANGUAGE plpgsql IMMUTABLE STRICT AS $$
DECLARE
  hex text := encode(showcase_sha256(name), 'hex');
  i int;
  acc bigint := 0;
  digit int;
BEGIN
  FOR i IN 1..64 LOOP
    digit := ('x' || substr(hex, i, 1))::bit(4)::int;
    acc := (acc * 16 + digit) % 1000000000;
  END LOOP;
  RETURN 1000000000 + acc;
END
$$;
-- Role normalization mirroring Rust normalize_manual_role.
CREATE OR REPLACE TEMP FUNCTION showcase_norm_role(role text)
RETURNS text
LANGUAGE plpgsql IMMUTABLE STRICT AS $$
DECLARE
  normalized text := lower(btrim(regexp_replace(role, '\s+', ' ', 'g')));
BEGIN
  IF normalized = '' THEN RETURN NULL; END IF;
  IF normalized = 'cover artist' THEN RETURN 'cover'; END IF;
  IF normalized = 'penciller' THEN RETURN 'penciler'; END IF;
  RETURN normalized;
END
$$;
-- Display cover URL mirroring covers::display_cover_url.
CREATE OR REPLACE TEMP FUNCTION showcase_display_cover_url(url text)
RETURNS text
LANGUAGE plpgsql IMMUTABLE STRICT AS $$
DECLARE
  scheme_end int; rest text; host_end int; host text; path_and_tail text;
  tail_start int; path text; tail text; segments text[];
  uploads_at int := NULL; variant_at int := NULL; i int; n int;
BEGIN
  IF url IS NULL THEN RETURN NULL; END IF;
  scheme_end := strpos(url, '://');
  IF scheme_end = 0 THEN RETURN url; END IF;
  IF lower(substring(url from 1 for scheme_end - 1)) NOT IN ('http', 'https') THEN
    RETURN url;
  END IF;
  rest := substring(url from scheme_end + 3);
  host_end := least(coalesce(nullif(strpos(rest, '/'), 0), 2147483647),
                    coalesce(nullif(strpos(rest, '?'), 0), 2147483647),
                    coalesce(nullif(strpos(rest, '#'), 0), 2147483647));
  IF host_end >= 2147483647 THEN RETURN url; END IF;
  host := substring(rest from 1 for host_end - 1);
  path_and_tail := substring(rest from host_end);
  IF lower(host) <> 'comicvine.gamespot.com' THEN RETURN url; END IF;
  tail_start := length(path_and_tail) + 1;
  IF position('?' in path_and_tail) > 0 THEN
    tail_start := least(tail_start, position('?' in path_and_tail));
  END IF;
  IF position('#' in path_and_tail) > 0 THEN
    tail_start := least(tail_start, position('#' in path_and_tail));
  END IF;
  path := substring(path_and_tail from 1 for tail_start - 1);
  tail := substring(path_and_tail from tail_start);
  segments := string_to_array(path, '/');
  n := coalesce(array_length(segments, 1), 0);
  FOR i IN 1..n LOOP
    IF segments[i] = 'uploads' THEN uploads_at := i; EXIT; END IF;
  END LOOP;
  IF uploads_at IS NULL THEN RETURN url; END IF;
  FOR i IN uploads_at + 1..n LOOP
    IF segments[i] IN ('original', 'scale_large', 'scale_medium', 'scale_small') THEN
      variant_at := i; EXIT;
    END IF;
  END LOOP;
  IF variant_at IS NULL THEN RETURN url; END IF;
  segments[variant_at] := 'scale_small';
  RETURN substring(url from 1 for length(url) - length(path_and_tail))
         || array_to_string(segments, '/') || tail;
END
$$;
"#;
