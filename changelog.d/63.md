### Added

- **CrossOver reports an NVIDIA GeForce RTX 5090 with driver 999.99 to games, in Wine and in each bottle's D3DMetal or DXMT settings alike, so games that check Wine's device list or WMI offer DLSS; Restore puts back CrossOver's own files.** ([8f61883](https://github.com/l7aromeo/cuvee/commit/8f618835875167116f4019dd5c070c3614e98715))
- **Installing GPTK also puts its `nvapi64.dll` and `nvngx.dll` into each D3DMetal bottle, signed by Cuvee's own root, which the bottle is set to trust; Restore puts back the bottle's own and takes the root out once nothing of Cuvee's is left there.** ([#26](https://github.com/l7aromeo/cuvee/pull/26), [#25](https://github.com/l7aromeo/cuvee/issues/25))
