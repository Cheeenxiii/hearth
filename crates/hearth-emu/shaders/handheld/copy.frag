// SPDX-FileCopyrightText: 2026 The Hearth Authors
// SPDX-License-Identifier: GPL-3.0-or-later

// Keeps a frame whose colours are already those of the screen.

uniform sampler2D Source;

void main() {
    FragColor = texture(Source, vTexCoord);
}
