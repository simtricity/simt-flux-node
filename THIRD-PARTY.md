# Third-party files

The MIT licence of this repository does not cover the files below. They are in
`crates/vflux/ui/third-party`, and are built into `vflux` for its browser
page. `fluxnode`, the program that runs on a device, does not contain them.

| File | What it is | Licence |
|---|---|---|
| `gsap.min.js` | GSAP 3.15.1, which moves things on the page. Copyright 2026, GreenSock | Standard "no charge" licence, <https://gsap.com/standard-license> |
| `ibm-plex-mono-latin-*.woff2` | IBM Plex Mono. Copyright 2017 IBM Corp. | SIL Open Font License 1.1, `OFL-ibm-plex-mono.txt` |
| `titillium-web-latin-600.woff2` | Titillium Web. Copyright 2009-2011 Accademia di Belle Arti di Urbino | SIL Open Font License 1.1, `OFL-titillium-web.txt` |

**GSAP** is unchanged. It is free to use, including in commercial work, but it is not open source and is not ours to license.
It has no licence file to copy here: its terms are on its website, <https://gsap.com/standard-license>. Read them before you use
or pass on this repository. They forbid using GSAP in a tool that competes with Webflow for building animations without code.
Keep the notice at the top of its file.

The **fonts** are subsets with Latin characters only.

The open-source Rust code built into both programs is listed in [LICENCES-RUST.txt](LICENCES-RUST.txt).
