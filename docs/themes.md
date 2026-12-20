# Themes and icons

```sh
cap theme list
cap theme current
cap theme preview
cap theme set midnight
cap theme path
cap ui --theme light
cap config icons
cap config icons auto
```

Type `/theme` in Home and use the arrows to compare palettes. Enter saves the selection and Esc restores the previous theme. You can also select **Theme** in `/settings` or run `cap theme preview [name]`. The launch option `--theme` overrides the starting theme. Saved preferences are in `ui.toml` in the Capsule data directory.

New installations use **Capsule Native**. Existing saved themes remain available. **Density** switches between comfortable and compact spacing. **Show mascot** controls the orange and lime half-block mark. A compact header, disabled color, ASCII display or disabled icons can also hide the mark.

## Built-in palettes

| Name | Appearance |
| --- | --- |
| `capsule-native` | Graphite, warm white text, lime focus and orange secondary highlights |
| `capsule-dark` | Neutral graphite, violet focus and high-contrast text |
| `midnight` | Dark charcoal with lavender accents |
| `monochrome` | Inherits terminal colors |
| `tokyo-night` | Cool charcoal with periwinkle focus |
| `catppuccin` | Dark surface with a soft mauve accent |
| `dracula` | Dark purple and lilac |
| `light` | Near-white surfaces and dark text |
| `terminal` | Uses the terminal's standard palette and background |

Color depth can be Auto, TrueColor, 256, 16 or disabled. Auto uses true color on Windows or when COLORTERM advertises it. On other terminals Capsule checks TERM for 256-color support before falling back to 16 colors. `NO_COLOR` or `--no-color` disables color. ASCII mode and optional Nerd Font symbols are separate settings.

## Icon modes

Run `cap config icons` to see the saved mode. In **Settings → Icons**, preview the available symbols before pressing Enter. The CLI accepts the same names.

| Command | Result |
| --- | --- |
| `cap config icons auto` | Use Unicode unless ASCII display is enabled. |
| `cap config icons unicode` | Use standard symbols without a patched font. |
| `cap config icons nerd` | Use Nerd Font glyphs. The CLI prints a sample when switching to this mode. |
| `cap config icons ascii` | Use simple text markers for icons. |
| `cap config icons none` | Hide optional icons. |

Capsule never installs fonts or changes the terminal profile. If symbols show as boxes or columns drift, switch to Unicode or ASCII. **ASCII mode** takes priority over font-specific glyphs and respects `none`.

## Local TOML overrides

Create the directory printed by `cap theme path` if needed. Save the following file as `ember.toml` and run `cap theme preview ember`. Choose a unique name of up to 64 ASCII letters, digits, underscores or hyphens. Built-in names are reserved.

```toml
background = "#101010"
surface = "#181818"
elevated = "#212121"
input = "#1C1C1C"
selection = "#292929"
border = "#333333"
accent = "#F5AB62"
secondary_accent = "#D5FA45"
text = "#F5F5F5"
secondary = "#A3A3A3"
muted = "#888888"
success = "#4ADE80"
warning = "#FBBF24"
error = "#F87171"
info = "#60A5FA"
```

All keys are optional. Custom themes continue to inherit unspecified values from the Capsule Dark base. Use a regular UTF-8 file of at most 8 KiB. Links, unknown keys and invalid colors are rejected. A broken saved theme falls back to the default. Run `cap theme set capsule-native` to select the new default or `cap theme set capsule-dark` for the previous palette. See [terminal compatibility](terminal-compatibility.md) for contrast and font issues.
