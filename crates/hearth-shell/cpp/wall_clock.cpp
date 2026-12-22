#include "hearth-shell/cpp/wall_clock.h"

#include <QtCore/QDateTime>
#include <QtCore/QLocale>
#include <QtCore/QLoggingCategory>
#include <QtCore/QSocketNotifier>

#include <unicode/dtptngen.h>
#include <unicode/locid.h>

#include <cerrno>
#include <cstdint>
#include <ctime>
#include <sys/timerfd.h>
#include <unistd.h>

namespace hearth {

namespace {

Q_LOGGING_CATEGORY(lcClock, "hearth.clock")

// An ICU skeleton: the fields wanted, which the locale orders and punctuates.
// "j" is the locale's preferred hour cycle.
constexpr char timeSkeleton[] = "jmm";

std::unique_ptr<icu::SimpleDateFormat> timeFormat()
{
    UErrorCode status = U_ZERO_ERROR;
    const QByteArray tag = QLocale().bcp47Name().toLatin1();
    const icu::Locale locale = icu::Locale::forLanguageTag(tag.constData(), status);
    const std::unique_ptr<icu::DateTimePatternGenerator> generator(
        icu::DateTimePatternGenerator::createInstance(locale, status));
    if (U_FAILURE(status)) {
        qCCritical(lcClock) << "no time patterns for" << tag << u_errorName(status);
        return nullptr;
    }
    const icu::UnicodeString pattern =
        generator->getBestPattern(icu::UnicodeString(timeSkeleton, -1, US_INV), status);
    auto format = std::make_unique<icu::SimpleDateFormat>(pattern, locale, status);
    if (U_FAILURE(status)) {
        qCCritical(lcClock) << "no time format for" << tag << u_errorName(status);
        return nullptr;
    }
    return format;
}

} // namespace

WallClock::WallClock(QObject *parent)
    : QObject(parent)
    , m_format(timeFormat())
{
    m_timer = timerfd_create(CLOCK_REALTIME, TFD_CLOEXEC | TFD_NONBLOCK);
    if (m_timer < 0) {
        qCCritical(lcClock) << "cannot create the clock timer:" << qt_error_string(errno);
    } else {
        m_notifier = new QSocketNotifier(m_timer, QSocketNotifier::Read, this);
        connect(m_notifier, &QSocketNotifier::activated, this, &WallClock::expired);
    }
    read();
    arm();
}

WallClock::~WallClock()
{
    if (m_timer >= 0) {
        close(m_timer);
    }
}

void WallClock::read()
{
    if (!m_format) {
        return;
    }
    icu::UnicodeString text;
    m_format->format(static_cast<UDate>(QDateTime::currentMSecsSinceEpoch()), text);
    QString time(reinterpret_cast<const QChar *>(text.getBuffer()), text.length());
    if (time != m_time) {
        m_time = std::move(time);
        Q_EMIT changed();
    }
}

// Expires at the start of the next minute of the wall clock, or as soon as
// the wall clock is set or the system wakes. TFD_TIMER_CANCEL_ON_SET only
// sees a step of the clock once the timer is armed: a step back between
// reading the clock and arming the timer would delay the next minute, so
// the clock is read again after arming, and a step back reads and arms anew.
void WallClock::arm()
{
    if (m_timer < 0) {
        return;
    }
    for (;;) {
        timespec armedAt {};
        if (clock_gettime(CLOCK_REALTIME, &armedAt) < 0) {
            qCCritical(lcClock) << "cannot read the wall clock:" << qt_error_string(errno);
            return;
        }
        itimerspec at {};
        at.it_value.tv_sec = (armedAt.tv_sec / 60 + 1) * 60;
        if (timerfd_settime(m_timer, TFD_TIMER_ABSTIME | TFD_TIMER_CANCEL_ON_SET, &at, nullptr)
            < 0) {
            qCCritical(lcClock) << "cannot arm the clock timer:" << qt_error_string(errno);
            return;
        }
        timespec now {};
        if (clock_gettime(CLOCK_REALTIME, &now) < 0) {
            qCCritical(lcClock) << "cannot read the wall clock:" << qt_error_string(errno);
            return;
        }
        const bool steppedBack = now.tv_sec < armedAt.tv_sec
            || (now.tv_sec == armedAt.tv_sec && now.tv_nsec < armedAt.tv_nsec);
        if (!steppedBack) {
            return;
        }
        read();
    }
}

void WallClock::expired()
{
    std::uint64_t expirations = 0;
    // ECANCELED: the wall clock jumped. Either way it is read again.
    if (::read(m_timer, &expirations, sizeof expirations) < 0 && errno == EAGAIN) {
        return;
    }
    read();
    arm();
}

} // namespace hearth
