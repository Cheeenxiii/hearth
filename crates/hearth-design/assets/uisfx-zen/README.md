# UI SFX, the Zen pack

`back.wav`, `close.wav`, `error.wav`, `hover.wav`, `notification.wav`,
`open.wav`, `press.wav`, `select.wav`, `start.wav` and `toggle-on.wav`: the
Zen pack of UI SFX 0.4.0 (<https://github.com/romainsimon/uisfx>, tag
`v0.4.0`, commit `c80bb9f9d0e89ba0c75841c6ca5ad455858174a1`), published as Ogg
Opus files in `packages/uisfx/sounds/zen`. They are decoded to WAV and not
altered otherwise, each with FFmpeg 6.1.1:

```sh
ffmpeg -i <name>.ogg -map_metadata -1 -fflags +bitexact -flags:a +bitexact -c:a pcm_s16le <name>.wav
```

CC0-1.0: `LICENSE-AUDIO` is the project's own, which the image installs.
