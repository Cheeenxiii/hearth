import QtQml
import Hearth.Shell

QtObject {
    id: root

    property int failures: 0
    property int changes: 0

    readonly property Connections clock: Connections {
        target: WallClock

        function onChanged() {
            root.changes += 1;
        }
    }

    function check(what: string, holds: bool) {
        if (!holds) {
            console.error("failed:", what);
            failures += 1;
        }
    }

    // The hours and minutes now at an offset from UTC, in minutes.
    function timeAt(offset: int, hourCycle: int): string {
        const at = new Date(Date.now() + offset * 60000);
        const hour = at.getUTCHours();
        const shown = hourCycle === WallClock.TwelveHour ? hour % 12 || 12 : hour;
        return [shown, at.getUTCMinutes()].join(":");
    }

    function shownTime(): string {
        return WallClock.time.match(/\d+/g).map(Number).join(":");
    }

    // The minute may pass between two readings of the clock.
    function checkTime(offset: int, hourCycle: int) {
        const before = timeAt(offset, hourCycle);
        WallClock.hourCycle = hourCycle;
        const shown = shownTime();
        const after = timeAt(offset, hourCycle);
        check(`${WallClock.time} at ${WallClock.timeZone}`, shown === before || shown === after);
    }

    Component.onCompleted: {
        // None has summer time.
        const zones = [["Asia/Kathmandu", 345], ["America/Phoenix", -420], ["Asia/Tokyo", 540]];
        for (const [zone, offset] of zones) {
            const seen = changes;
            WallClock.timeZone = zone;
            check(`${zone} is announced`, changes > seen);
            check(`${zone} is taken`, WallClock.timeZone === zone);
            checkTime(offset, WallClock.TwentyFourHour);
            checkTime(offset, WallClock.TwelveHour);
        }

        WallClock.hourCycle = WallClock.TwentyFourHour;
        check("no day period in 24 hours", /^\d+\D\d+$/.test(WallClock.time));
        WallClock.hourCycle = WallClock.TwelveHour;
        check("a day period in 12 hours", !/^\d+\D\d+$/.test(WallClock.time));

        WallClock.timeZone = "Pacific/Pago_Pago";
        const west = WallClock.today;
        WallClock.timeZone = "Pacific/Kiritimati";
        check("the date is that of the zone", WallClock.today > west);

        // 1 July 2026 is the Julian day 2461223.
        const moment = Date.UTC(2026, 5, 30, 20, 0);
        WallClock.timeZone = "Asia/Tokyo";
        check("a moment has the day of the zone", WallClock.day(moment, 2461223) === "Today");
        WallClock.timeZone = "America/Phoenix";
        check("and another day in another", WallClock.day(moment, 2461223) === "Yesterday");

        Qt.exit(failures);
    }
}
