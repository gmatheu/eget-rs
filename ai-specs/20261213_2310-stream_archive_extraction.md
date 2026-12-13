# Stream archive extraction

**Date:** 20261213_2310
**Feature:** Archive entries are read in one streaming pass. Only the files
that are chosen are read into memory. Installing `pandoc` for `linux/amd64`
now peaks at 215 MB of memory instead of 477 MB.

## Request

Issue #8: `src/extract.rs` decompressed each archive into one buffer and then
held the bytes of every entry in memory next to it, before choosing a file.
The pandoc archive is 36,635,549 bytes compressed and its binary is about
170 MB.

## Clarifications

These decisions were made while implementing the request. Do not re-litigate
them without a reason.

- **The compressed asset stays in memory.** The SHA-256 checks in
  `src/verify.rs` hash the whole asset, and `--download-only` writes it out.
  Spooling the download to a file would need a streaming hash and a second
  path through the verifiers. That is not part of this change.
- **One pass, not two.** Each entry is offered to the chooser as it is read.
  The bytes of an entry are read only when the entry becomes part of the
  result: the single chosen file, a candidate, or a file below a chosen
  directory. The rest of the archive is decompressed and skipped.
- **The pass stops after a single chosen file.** When the chooser names a
  file directly and `--all` is not set, nothing after it is decompressed. A
  chosen directory is different: everything below it belongs to it, so the
  pass goes on to the end of the archive.
- **The selection rules are the ones of the old `extract_archive`.** An
  entry below a chosen directory is not offered on its own. The return value
  and the error strings of `extract` are unchanged.
- **`install` no longer copies the chosen files.** It used to keep one copy
  to write and push a clone of it into a list. It now moves the files into
  one list. It also drops the compressed asset before writing them.
- **Single-file compressed assets are unchanged.** A lone `.gz`, `.bz2`,
  `.xz`, or `.zst` file is decompressed into memory, because the result is
  that file.

## Implementation

|File|Responsibility|
|---|---|
|`src/extract.rs`|`decompress_reader` decompresses the tar layer while it is read. `walk_tar` and `walk_zip` offer each entry to `Selection`, which holds the chosen files and calls back for the bytes of the ones it keeps. `extract` runs the walk and returns the result.|
|`src/install.rs`|Moves the chosen files into one list instead of cloning them, and drops the compressed asset before writing.|

`read_tar_entries`, `read_zip_entries`, `collect_children`, and
`extract_archive` are removed.

## Testing

- **Peak memory**, `--system linux/amd64 jgm/pandoc`, measured with
  `/usr/bin/time`. Before is one run with the previous code. After is the
  median of three runs with this code (214,968, 215,344, and 215,484 kB):

  | | Peak resident memory | Installed binary |
  |---|---|---|
  | Before | 477,240 kB | 169,845,072 bytes |
  | After | 215,344 kB | 169,845,072 bytes, same SHA-256 |

  The first step, streaming the entries, gave 381,336 kB. The rest came
  from removing the copy in `install`.
- **The existing `extract` tests pass unchanged**, for every archive format,
  the glob and binary choosers, a directory with links, and unsafe paths.
  Two of them failed until the pass was made to continue after a directory
  is chosen directly.
- **The choice between several files in one archive**, with a local archive
  that holds two executables: in a pseudo-terminal, answering `1` writes the
  first file, `2` the second, and `3` (all) writes both. With standard input
  closed the install stops with `Error reading selection` and exit code 1.
- **`scripts/smoke.sh`** passes.

## Not done

- **Streaming the download to a temporary file.** See the first decision.
  The compressed asset is still held in memory while it is extracted.
