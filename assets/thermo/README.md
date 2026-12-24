# Group-contribution PC-SAFT data

Used by `src/thermo/` for the physical-property estimates in the Analysis panel.

| File | Source |
|---|---|
| `sauer2014_homo.json` | feos v0.11.0, `parameters/pcsaft/sauer2014_homo.json` (verbatim) |
| `sauer2014_smarts.json` | feos v0.11.0, `parameters/pcsaft/sauer2014_smarts.json` (verbatim) |
| `LICENSE-feos.txt` | feos v0.11.0, `license-mit` |

feos: <https://github.com/feos-org/feos>, dual-licensed MIT OR Apache-2.0. The MIT notice is in
`LICENSE-feos.txt`.

The parameters are those of

> E. Sauer, M. Stavrou, J. Gross, "Comparison between a Homo- and a Heterosegmented Group
> Contribution Approach Based on the Perturbed-Chain Polar Statistical Associating Fluid Theory
> Equation of State", *Ind. Eng. Chem. Res.* **2014**, 53, 14854–14864.
> doi:[10.1021/ie502203w](https://doi.org/10.1021/ie502203w)

To update, copy the files from a newer feos tag unchanged and run `cargo test thermo`.
