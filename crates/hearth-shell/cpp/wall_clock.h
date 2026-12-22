#pragma once

#include <QtCore/QObject>
#include <QtCore/QString>
#include <QtQml/qqmlregistration.h>

#include <memory>

#include <unicode/smpdtfmt.h>

class QSocketNotifier;

namespace hearth {

// The time of day, as the status bar and the HOME menu show it, in the
// format of the interface's locale. It is read again at every
// minute of the wall clock and whenever the wall clock jumps: a change of
// the clock, and a wake from sleep, which the kernel reports to a
// cancel-on-set realtime timer. Neither waits for a monotonic timer, which
// stands still while the system sleeps. ICU reads the time zone once; a
// change of zone is followed once Settings can make one.
class WallClock : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON
    Q_PROPERTY(QString time READ time NOTIFY changed)

public:
    explicit WallClock(QObject *parent = nullptr);
    ~WallClock() override;

    // Hours and minutes, in the locale's hour cycle.
    QString time() const { return m_time; }

Q_SIGNALS:
    void changed();

private:
    void read();
    void arm();
    void expired();

    std::unique_ptr<icu::SimpleDateFormat> m_format;
    int m_timer = -1;
    QSocketNotifier *m_notifier = nullptr;
    QString m_time;
};

} // namespace hearth
