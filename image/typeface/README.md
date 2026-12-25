# Manrope

`Manrope.ttf` is the interface typeface: the variable font Manrope 4.505, in the
build of Google Fonts, `ofl/manrope/Manrope[wght].ttf` of
<https://github.com/google/fonts> at commit
`ba5b6e57f9ba58c967fbe54dafb5eaa12fcc77c9`, unchanged but for its name.

Copyright 2018 The Manrope Project Authors, under the SIL Open Font License 1.1
(`OFL.txt`).

The image installs it, and so does `CI`, whose captures and measures of the text
must show the same file. On a development machine:

```sh
install -D --mode=0644 --target-directory="$HOME/.local/share/fonts" image/typeface/Manrope.ttf
fc-cache --force
```
