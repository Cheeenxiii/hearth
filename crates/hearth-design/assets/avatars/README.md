# Pictures of the player profiles

One directory per collection (`docs/design/assets.md`, "Avatars"), with its own
README for the authors, the sources, the licence and what was changed. 222 JPEG
files of 384 pixels a side, quality 92, without chroma subsampling.

`src/avatars.rs` lists them in the order they show. A profile stores a picture
as `<collection>/<file name without .jpg>`, so a picture that has shipped is
never renamed. The image installs the pictures under `/usr/share/hearth/avatars/`,
and these READMEs and the licences under `/usr/share/licenses/hearth-avatars/`.

In every collection but Prints, a flat tone with a slight vertical gradient,
one of six, was put behind the drawing.

The files carry Content Credentials (C2PA) that name Claude, the tool that
cropped, scaled and saved them. The drawings are by the authors that each README
names.
