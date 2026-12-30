# Official runtime images

This file is generated from `images/official-images.json` by
`python3 images/official_images.py --write`; do not edit it by hand.
The official **image_id** is the intrinsic SHA-384 content identity of
the manifest bytes. The human **version/tag** is a release label; it is
not embedded in the image and is bumped when the official image changes.
Official builds require the pinned toolchain in
`compiler/toolchain-versions.json` (`OFFICIAL_IMAGE_BUILD=1`).

## Version axes

- `js-v1` — language **image profile** name: `js` = language, `v1` = profile generation.
- `v: 1` in `manifest.json` — **manifest format** version (also the `zksandbox/image/v1` hash-domain label), not a release version.
- `js-v1@0.1.1` / tag `image-js-v1-0.1.1` — human **official release** label for one published `image_id`; bump it whenever the image bytes change.

Only `image_id` is the identity (SHA-384 of the manifest bytes); the others are labels for the profile, format and release.

| image | version | tag | image_id | manifest sha256 | ELF sha256 | vk sha256 | artifact_hash | source commit | date |
|---|---|---|---|---|---|---|---|---|---|
| `js-v1` | `js-v1@0.1.1` | `image-js-v1-0.1.1` | `4004b3f91976d2473becfd12f524abe1610e878697751755c46af37572e0c361a5869491fe6693c90c6551a4d6b9e28a` | `1550d89840480ce651c49af9f460c6ae0741b5b4f2fc9c0c216554bb45b06917` | `f9d799a13586d3e6d0c1a668d8210eab052895c5bf878a86f1bd1a1fbc1517cc` | `088de8c452f22fd3488d07ec7159a50acd35b7079e6943d08e321f107508d79e` | `06b6add0c032e7aaa1c46426f72867fa17e102354a8edca8e3962e03120a39111c37113cc5c3c2039af8b6440ac7be19` | `c3f211e042fec845684ad10991e8b7f8c3e10a2871f16f2a891914f5b347e415` | 2026-12-30 |

## Custom builds vs the official reference

A local `zks compile` / `images/*/build.sh` with another compiler or linker
is a **custom image**: it builds normally, is a valid image for that run, and
is verified with the `vk` generated with its own bundle, but its `image_id`,
`vk` and proof bytes can differ from the official reference. No toolchain
warning or refusal is emitted for a custom build. Compare your compile output
or receipt `image_id` with the table above: a match identifies the official
image; otherwise keep/verify with your own generated `vk`.

Reproduce the official image and check this record:

```sh
OFFICIAL_IMAGE_BUILD=1 bash images/js-v1/build.sh
python3 images/official_images.py --check
```

The official release workflow publishes the record, manifest, `vk.bin`, ELF
and artifact attached to the `image-js-v1-<version>` GitHub release/tag when
the record changes; bump the record version via `--write --version` when the
image changes.
