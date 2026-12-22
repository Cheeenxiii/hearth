#pragma once

#include <QtCore/QObject>
#include <QtCore/QString>
#include <QtQml/qqmlregistration.h>

#include <unicode/timezone.h>

#include <memory>

class QSocketNotifier;

namespace hearth {

// The time and date of day, as the status bar, the HOME menu and the
// companion show them, in the formats of the default locale. They are read
// again at every minute of the wall clock and whenever the wall clock jumps:
// a change of the clock, and a wake from sleep, which the kernel reports to a
// cancel-on-set realtime timer. Neither waits for a monotonic timer, which
// stands still while the system sleeps. The time zone is the system's at
// first, then the one it is given, which the shell follows through timedated.
class WallClock : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON
    Q_PROPERTY(QString time READ time NOTIFY changed)
    Q_PROPERTY(QString date READ date NOTIFY changed)
    Q_PROPERTY(QString fullDate READ fullDate NOTIFY changed)
    Q_PROPERTY(qint64 today READ today NOTIFY changed)
    Q_PROPERTY(QString timeZone READ timeZone WRITE setTimeZone NOTIFY changed)
    Q_PROPERTY(HourCycle hourCycle READ hourCycle WRITE setHourCycle NOTIFY changed)

public:
    enum class HourCycle {
        // The one the locale prefers, until the shell gives one.
        Locale,
        TwentyFourHour,
        TwelveHour,
    };
    Q_ENUM(HourCycle)

    explicit WallClock(QObject *parent = nullptr);
    ~WallClock() override;

    // Takes the formats of the default locale, which changed.
    void followLocale();

    // Its id in the tz database.
    QString timeZone() const;
    void setTimeZone(const QString &id);

    HourCycle hourCycle() const { return m_hourCycle; }
    void setHourCycle(HourCycle cycle);

    // Hours and minutes, in the hour cycle.
    QString time() const { return m_time; }
    // Weekday, day and month, without the year: "Monday 21 December".
    QString date() const { return m_date; }
    // Day, month and year: "21 December 2026".
    QString fullDate() const { return m_fullDate; }
    // The Julian day of the date.
    qint64 today() const { return m_today; }

    // The day of a moment, in milliseconds since the Unix epoch, as seen on
    // the Julian day `today`: "Today", "Yesterday", the weekday up to a week
    // back, then "3 November", with the year when it is not the current one.
    Q_INVOKABLE QString day(qint64 moment, qint64 today) const;
    // The time of a moment, as `time` shows the present one.
    Q_INVOKABLE QString timeOf(qint64 moment) const;

Q_SIGNALS:
    void changed();

private:
    struct Formats;

    void reformat();
    void loadFormats();
    // Reads the clock; returns whether what is shown changes.
    bool update();
    void read();
    void arm();
    void expired();

    std::unique_ptr<icu::TimeZone> m_zone;
    HourCycle m_hourCycle = HourCycle::Locale;
    std::unique_ptr<Formats> m_formats;
    int m_timer = -1;
    QSocketNotifier *m_notifier = nullptr;
    QString m_time;
    QString m_date;
    QString m_fullDate;
    qint64 m_today = 0;
};

} // namespace hearth
