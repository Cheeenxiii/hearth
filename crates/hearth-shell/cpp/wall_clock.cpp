#include "hearth-shell/wall_clock.h"

#include "hearth-shell/time_zone.h"

#include <QtCore/QDateTime>
#include <QtCore/QLocale>
#include <QtCore/QLoggingCategory>
#include <QtCore/QSocketNotifier>

#include <unicode/dtptngen.h>
#include <unicode/locid.h>
#include <unicode/smpdtfmt.h>

#include <cerrno>
#include <cstdint>
#include <ctime>
#include <sys/timerfd.h>
#include <unistd.h>

namespace hearth {

namespace {

Q_LOGGING_CATEGORY(lcClock, "hearth.clock")

// ICU skeletons: the fields wanted, which the locale orders and punctuates.
constexpr char dateSkeleton[] = "EEEEdMMMM";
constexpr char weekdaySkeleton[] = "EEEE";
constexpr char dayMonthSkeleton[] = "dMMMM";
constexpr char dayMonthYearSkeleton[] = "dMMMMy";

// "j" is the locale's preferred hour cycle.
const char *timeSkeleton(WallClock::HourCycle cycle)
{
    switch (cycle) {
    case WallClock::HourCycle::TwentyFourHour:
        return "Hmm";
    case WallClock::HourCycle::TwelveHour:
        return "hmm";
    case WallClock::HourCycle::Locale:
        break;
    }
    return "jmm";
}

std::unique_ptr<icu::SimpleDateFormat> formatFor(icu::DateTimePatternGenerator &generator,
                                                 const icu::Locale &locale,
                                                 const icu::TimeZone &zone, const char *skeleton)
{
    UErrorCode status = U_ZERO_ERROR;
    const icu::UnicodeString pattern =
        generator.getBestPattern(icu::UnicodeString(skeleton, -1, US_INV), status);
    auto format = std::make_unique<icu::SimpleDateFormat>(pattern, locale, status);
    if (U_FAILURE(status)) {
        qCCritical(lcClock) << "no date format for" << skeleton << u_errorName(status);
        return nullptr;
    }
    format->setTimeZone(zone);
    // Each stands on its own, not within a sentence.
    format->setContext(UDISPCTX_CAPITALIZATION_FOR_STANDALONE, status);
    if (U_FAILURE(status)) {
        qCWarning(lcClock) << "no standalone form for" << skeleton << u_errorName(status);
    }
    return format;
}

QString formatted(const icu::SimpleDateFormat *format, UDate now)
{
    if (!format) {
        return QString();
    }
    icu::UnicodeString text;
    format->format(now, text);
    return QString(reinterpret_cast<const QChar *>(text.getBuffer()), text.length());
}

} // namespace

struct WallClock::Formats
{
    std::unique_ptr<icu::SimpleDateFormat> time;
    std::unique_ptr<icu::SimpleDateFormat> date;
    std::unique_ptr<icu::SimpleDateFormat> weekday;
    std::unique_ptr<icu::SimpleDateFormat> dayMonth;
    std::unique_ptr<icu::SimpleDateFormat> dayMonthYear;
};

WallClock::WallClock(QObject *parent)
    : QObject(parent)
    , m_zone(icu::TimeZone::detectHostTimeZone())
{
    loadFormats();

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

void WallClock::followLocale()
{
    reformat();
}

QString WallClock::timeZone() const
{
    icu::UnicodeString id;
    m_zone->getID(id);
    return QString(reinterpret_cast<const QChar *>(id.getBuffer()), id.length());
}

void WallClock::setTimeZone(const QString &id)
{
    if (id == timeZone()) {
        return;
    }
    m_zone = hearth::timeZone(
        icu::UnicodeString(reinterpret_cast<const char16_t *>(id.utf16()), id.size()));
    reformat();
}

void WallClock::setHourCycle(HourCycle cycle)
{
    if (cycle == m_hourCycle) {
        return;
    }
    m_hourCycle = cycle;
    reformat();
}

// What `day` answers changes too, whether or not the time does.
void WallClock::reformat()
{
    loadFormats();
    update();
    Q_EMIT changed();
}

void WallClock::loadFormats()
{
    m_formats = std::make_unique<Formats>();
    UErrorCode status = U_ZERO_ERROR;
    const QByteArray tag = QLocale().bcp47Name().toLatin1();
    const icu::Locale locale = icu::Locale::forLanguageTag(tag.constData(), status);
    std::unique_ptr<icu::DateTimePatternGenerator> generator(
        icu::DateTimePatternGenerator::createInstance(locale, status));
    if (U_FAILURE(status)) {
        qCCritical(lcClock) << "no date patterns for" << tag << u_errorName(status);
    } else {
        m_formats->time = formatFor(*generator, locale, *m_zone, timeSkeleton(m_hourCycle));
        m_formats->date = formatFor(*generator, locale, *m_zone, dateSkeleton);
        m_formats->weekday = formatFor(*generator, locale, *m_zone, weekdaySkeleton);
        m_formats->dayMonth = formatFor(*generator, locale, *m_zone, dayMonthSkeleton);
        m_formats->dayMonthYear = formatFor(*generator, locale, *m_zone, dayMonthYearSkeleton);
    }
}

QString WallClock::day(qint64 moment, qint64 today) const
{
    const QDate date = civil(*m_zone, moment).date();
    const auto at = static_cast<UDate>(moment);
    const qint64 ago = today - date.toJulianDay();
    if (ago == 0) {
        return tr("Today");
    }
    if (ago == 1) {
        return tr("Yesterday");
    }
    if (ago > 1 && ago < 7) {
        return formatted(m_formats->weekday.get(), at);
    }
    const bool thisYear = date.year() == QDate::fromJulianDay(today).year();
    return formatted((thisYear ? m_formats->dayMonth : m_formats->dayMonthYear).get(), at);
}

QString WallClock::timeOf(qint64 moment) const
{
    return formatted(m_formats->time.get(), static_cast<UDate>(moment));
}

bool WallClock::update()
{
    const qint64 moment = QDateTime::currentMSecsSinceEpoch();
    const auto now = static_cast<UDate>(moment);
    QString time = formatted(m_formats->time.get(), now);
    QString date = formatted(m_formats->date.get(), now);
    QString fullDate = formatted(m_formats->dayMonthYear.get(), now);
    const qint64 today = civil(*m_zone, moment).date().toJulianDay();
    const bool changes = time != m_time || date != m_date || fullDate != m_fullDate
        || today != m_today;
    m_time = std::move(time);
    m_date = std::move(date);
    m_fullDate = std::move(fullDate);
    m_today = today;
    return changes;
}

void WallClock::read()
{
    if (update()) {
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
