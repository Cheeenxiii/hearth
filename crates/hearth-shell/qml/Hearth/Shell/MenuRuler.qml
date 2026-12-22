import QtQuick

// The height that suits every row of a long list, which makes only those that
// show: a hidden row like them, holding the one that takes the most lines.
MenuRow {
    id: root

    required property int count
    readonly property var longest: {
        let longest = {
            text: "",
            value: ""
        };
        for (let i = 0; i < count; ++i) {
            const row = root.entry(i);
            if (row.value.length > longest.value.length && stacks(row.text, row.value))
                longest = row;
        }
        return longest;
    }

    // The `{ text, value }` of the row at an index: each list gives its own.
    function entry(index: int): var {
        return {
            text: "",
            value: ""
        };
    }

    visible: false
    text: longest.text
    value: longest.value
}
