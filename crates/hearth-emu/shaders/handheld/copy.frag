// SPDX-FileCopyrightText: 2026 The Hearth Authors
// SPDX-License-Identifier: GPL-3.0-or-later

uniform sampler2D Source;

void main() {
    FragColor = texture(Source, vTexCoord);
}
