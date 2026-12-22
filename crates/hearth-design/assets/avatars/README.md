# Pictures of the player profiles

One directory per collection, a tab of the pictures a player chooses from
(`docs/design/content.md`, "Pictures"), with its own README for the authors,
the sources, the licence and what was changed. 222 JPEG files of 384 pixels a
side, quality 92, without chroma subsampling: 384 covers the largest disc on a
1080-line screen, and "Who's playing?" on a 2160-line one.

`src/avatars.rs` lists them in the order they show. A profile stores a picture
as `<collection>/<file name without .jpg>`, so a picture that has shipped is
never renamed. The image installs the pictures under `/usr/share/hearth/avatars/`,
and these READMEs and the licences under `/usr/share/licenses/hearth-avatars/`.

In every collection but Prints, a flat tone with a slight vertical gradient,
one of six, was put behind the drawing.
