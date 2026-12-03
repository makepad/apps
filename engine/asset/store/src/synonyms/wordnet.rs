//! Vendored Princeton WordNet synonym tables for query expansion.
//!
//! Source:    Princeton WordNet 3.1 database files (`data.noun`, `data.adj`,
//!            `data.verb`) from
//!            <https://wordnetcode.princeton.edu/wn3.1.dict.tar.gz>
//! License:   WordNet 3.1, Copyright 2011 by Princeton University, all rights
//!            reserved. The full notice heads every data file in the tarball
//!            and ships with this crate as `LICENSES/WordNet-3.1.txt`. It
//!            governs this extract, which reproduces synset membership only.
//! Extracted: 2026-08-28
//!
//! What is kept: the synsets of the concrete lexicographer files - every
//! adjective file, plus noun.Tops/animal/artifact/attribute/body/food/
//! location/object/person/phenomenon/plant/quantity/shape/substance and
//! verb.contact/verb.motion. An asset catalog describes things, not
//! abstractions, and the abstract files are where the polysemy lives.
//! Members are single lowercase ASCII-alphanumeric words of 2..=32 bytes -
//! exactly the tokens `search::tokenize_into` can produce, so every entry is
//! a term the index could actually hold. Dropped: groups left with fewer than
//! two members, groups over 12 members, and words appearing in more than four
//! groups (polysemy noise). Groups and members are sorted and deduplicated,
//! so regeneration is byte-exact.
//!
//! Regenerate both payloads from the apps repository with an extracted copy of the dictionary:
//!
//! ```text
//! WN_DICT=/path/to/dict python3 - <<'PY'
//! import os, re
//! from pathlib import Path
//! D = os.environ["WN_DICT"]
//! P = Path("engine/asset/store/src/synonyms")
//! KEEP = set("00 01 03 05 06 07 08 13 15 17 18 19 20 23 25 27 35 38 44".split())
//! syn = []
//! for f in ("noun", "adj", "verb"):
//!     for l in open(D + "/data." + f, encoding="latin-1"):
//!         if l.startswith("  "):
//!             continue
//!         p = l.split(" ")
//!         if len(p) < 5 or p[1] not in KEEP:
//!             continue
//!         try:
//!             n = int(p[3], 16)
//!         except ValueError:
//!             continue
//!         w = []
//!         for i in range(n):
//!             t = re.sub(r"\(.*\)$", "", p[4 + 2 * i]).lower()
//!             if re.fullmatch("[a-z0-9]{2,32}", t) and t not in w:
//!                 w.append(t)
//!         if 2 <= len(w) <= 12:
//!             syn.append(tuple(sorted(w)))
//! syn = sorted(set(syn))
//! seen = {}
//! for g in syn:
//!     for w in g:
//!         seen[w] = seen.get(w, 0) + 1
//! out = sorted({" ".join(w for w in g if seen[w] <= 4) for g in syn if sum(seen[w] <= 4 for w in g) >= 2})
//! idx, at = [], 0
//! for line in out:
//!     for w in line.split(" "):
//!         idx.append((w, at))
//!         at += len(w) + 1
//! idx.sort()
//! (P / "wordnet_words.bin").write_bytes("".join(g + "\0" for g in out).encode("ascii"))
//! (P / "wordnet_offsets.bin").write_bytes(b"".join(o.to_bytes(4, "little") for _, o in idx))
//! PY
//! ```

/// Synonym groups: words joined by ' ', groups terminated by '\0' (NUL so git/Windows never converts LF->CRLF). Pure ASCII.
pub(super) static WORDNET_BLOB: &[u8; 340_679] = include_bytes!("wordnet_words.bin");

/// Little-endian byte offsets sorted by word, then by offset for ties.
static WORDNET_OFFSETS_LE: &[u8; 37_611 * 4] = include_bytes!("wordnet_offsets.bin");

pub(super) const fn index_len() -> usize {
    WORDNET_OFFSETS_LE.len() / 4
}

pub(super) fn index_at(i: usize) -> u32 {
    assert!(i < index_len());
    let start = i * 4;
    u32::from_le_bytes([
        WORDNET_OFFSETS_LE[start],
        WORDNET_OFFSETS_LE[start + 1],
        WORDNET_OFFSETS_LE[start + 2],
        WORDNET_OFFSETS_LE[start + 3],
    ])
}
