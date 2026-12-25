# Click & Chime

`kalimba_note_03.wav`, `reward_chime_01.wav` and `reward_chime_06.wav`: sounds
of Click & Chime 1.1.1 by Angelo Jabonite, dedicated to the public domain under
[CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/). `LICENSE` is the
notice of the author.

They come from <https://github.com/DAJabonite/click-and-chime-free>, commit
`6d242f53e71f93aa10394a08f3994660bd96a82d`, as WAV files at 44.1 kHz in
`samples`. They are converted to 48 kHz and not altered otherwise, each with
FFmpeg 6.1.1:

```sh
ffmpeg -i <name>.wav -map_metadata -1 -fflags +bitexact -flags:a +bitexact -ar 48000 -c:a pcm_s16le <name>.wav
```
