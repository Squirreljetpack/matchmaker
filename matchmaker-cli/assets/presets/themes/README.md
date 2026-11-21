# Theme catalogue

Color themes for Matchmaker. Each file under `themes/` is a standalone override
that sets the palette, borders, and match/selection styles.

## Usage

```sh
mm -o themes
mm -o themes/dracula
```

The first form opens the theme picker; the second applies a theme to your normal
Matchmaker configuration. The picker is `themes/main.toml` on unix and
`themes/win.main.toml` on Windows, and `theme` is the same picker under a
shorter name. Either picker lists only the theme files, skipping `main.toml` and
the other platform's picker.

`@reload` reapplies the highlighted theme to the picker itself and keeps the
cursor position, while `@accept` launches a new Matchmaker instance with that
theme, so themes can be compared without editing the config.

## Themes

Borders follow one of these patterns: picker and preview framed, an outer frame
with a preview divider, picker only, or a preview divider with automatic sides.
A preview divider is never combined with a results border, and most themes
supply their own background so their contrast survives light and dark terminal
themes.

| Theme                  | Description                                                     |
| ---------------------- | --------------------------------------------------------------- |
| **`amber-crt`**        | Amber phosphor CRT with grid separators and an inverted cursor  |
| **`ansi-blue`**        | Twilight slate in 16 ANSI colors with blue framing              |
| **`ansi-cyan`**        | Classic 16-color palette with a rounded frame and cyan pill     |
| **`ansi-gold`**        | Vintage amber CRT with a rounded yellow frame                   |
| **`ansi-line`**        | Cyberpunk magenta rule and a yellow-on-red selection bar        |
| **`ansi-monochrome`**  | Borderless stark monochrome with reverse-video selection        |
| **`catppuccin-mocha`** | Soothing pastel dark palette with mauve accents                 |
| **`dracula`**          | Dark gothic palette with a purple frame and pink matches        |
| **`everforest`**       | Warm nature palette with forest green and amber accents         |
| **`fzf-classic`**      | Borderless FZF Classic with a red prompt and reverse cursor     |
| **`github-dark`**      | Primer dark with a thick outer frame and blue matches           |
| **`github-light`**     | Clean Primer light with a rounded gray frame                    |
| **`gruvbox-dark`**     | Warm retro palette with double-line horizontal borders          |
| **`magenta-line`**     | Cyberpunk magenta rule with LightBlue text                      |
| **`minimal-mono`**     | Ultra-clean borderless monochrome, typographic contrast         |
| **`monokai-pro`**      | High-contrast editor look with double borders and lime matches  |
| **`nord`**             | Cool arctic frost palette with ice blue highlights              |
| **`one-dark`**         | Atom One Dark palette with an outer frame and golden selection  |
| **`rose-pine`**        | Muted dark Soho palette with rose gold matches                  |
| **`solarized-dark`**   | Solarized dark with a cyan prompt and dotted framing            |
| **`solarized-light`**  | Solarized Light with a warm cream background                    |
| **`tokyo-night`**      | Deep midnight palette with dashed separators and orange matches |
