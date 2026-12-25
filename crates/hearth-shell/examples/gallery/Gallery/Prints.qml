pragma Singleton

import QtQml

// Free pictures and invented names, in place of covers.
QtObject {
    readonly property list<var> all: [
        ["Tidewater", "goose"],
        ["Copper Lantern", "tiger"],
        ["Night Orchard", "owl-on-bare-branch"],
        ["Snowbound", "heron-in-snow"],
        ["Two Rivers", "mandarin-duck"],
        ["The Long Winter", "crow-in-snow"],
        ["Paper Garden", "macaw"],
        ["Low Clouds", "hawk"],
        ["Moss Hollow", "kingfisher"],
        ["Opal Ridge", "goldfish"],
        ["Amber Coast", "rooster"],
        ["Quiet Harbour", "night-heron"]
    ].map(([name, file]) => ({
                name: name,
                cover: Qt.resolvedUrl(`../../../../hearth-design/assets/avatars/prints/${file}.jpg`)
            }))

    // `count` of them from `first` on.
    function some(first: int, count: int): list<var> {
        return Array.from({
            length: count
        }, (_, i) => all[(first + i) % all.length]);
    }
}
