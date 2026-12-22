# Material sound resources

`alert_error-03.wav`, `hero_simple-celebration-03.wav`,
`navigation-cancel.wav`, `navigation_forward-selection-minimal.wav`,
`notification_simple-01.wav`, `notification_simple-02.wav`,
`state-change_confirm-up.wav`, `ui_lock.wav`, `ui_tap-variant-01.wav` and
`ui_unlock.wav`: sounds of the [Material sound
resources](https://m2.material.io/design/sound/sound-resources.html) by
Google, licensed under [CC BY
4.0](https://creativecommons.org/licenses/by/4.0/), whose text is `LICENSE`.

They come from the copy in
<https://github.com/nana-4/materia-sound-theme>, commit
`10d30e9a01af4dec6a9cf94317c9536fec5a24f4`, as Ogg Vorbis files in
`material_product_sounds`. They are decoded to WAV and not altered otherwise,
each with FFmpeg 6.1.1:

```sh
ffmpeg -i <name>.ogg -map_metadata -1 -fflags +bitexact -flags:a +bitexact -c:a pcm_s16le <name>.wav
```
