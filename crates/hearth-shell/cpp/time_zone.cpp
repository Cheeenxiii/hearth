#include "hearth-shell/time_zone.h"

#include "hearth-shell/src/bridge/clock.cxx.h"

#include <QtCore/QLoggingCategory>
#include <QtCore/QTimeZone>

#include <unicode/basictz.h>
#include <unicode/coll.h>
#include <unicode/locid.h>
#include <unicode/tznames.h>

#include <algorithm>
#include <stdexcept>
#include <string>
#include <utility>
#include <vector>

namespace hearth {

namespace {

Q_LOGGING_CATEGORY(lcTimeZone, "hearth.timezone")

template<typename Text>
icu::UnicodeString fromRust(const Text &text)
{
    return icu::UnicodeString::fromUTF8(
        icu::StringPiece(text.data(), static_cast<std::int32_t>(text.size())));
}

std::string toUtf8(const icu::UnicodeString &text)
{
    std::string utf8;
    text.toUTF8String(utf8);
    return utf8;
}

void check(UErrorCode status, const char *what)
{
    if (U_FAILURE(status)) {
        throw std::runtime_error(std::string(what) + ": " + u_errorName(status));
    }
}

// Empty for a time zone ICU does not know.
icu::UnicodeString canonical(const icu::UnicodeString &id)
{
    UErrorCode status = U_ZERO_ERROR;
    icu::UnicodeString canonical;
    icu::TimeZone::getCanonicalID(id, canonical, status);
    return U_SUCCESS(status) ? canonical : icu::UnicodeString();
}

icu::Locale localeOf(rust::Str name)
{
    return icu::Locale(std::string(name).c_str());
}

std::unique_ptr<icu::TimeZoneNames> namesIn(const icu::Locale &locale)
{
    UErrorCode status = U_ZERO_ERROR;
    std::unique_ptr<icu::TimeZoneNames> names(icu::TimeZoneNames::createInstance(locale, status));
    check(status, "no time zone names");
    return names;
}

// A time zone without a city, such as UTC, goes by the last part of its id.
icu::UnicodeString cityName(const icu::TimeZoneNames &names, const icu::UnicodeString &id)
{
    icu::UnicodeString name;
    names.getExemplarLocationName(canonical(id), name);
    if (name.isEmpty()) {
        name = icu::UnicodeString(id, id.lastIndexOf(u'/') + 1);
        name.findAndReplace(u"_", u" ");
    }
    return name;
}

City cityOf(const icu::UnicodeString &id, const icu::UnicodeString &name, std::int64_t moment)
{
    return City {
        .id = toUtf8(id),
        .name = toUtf8(name),
        .offset_minutes = civil(*timeZone(id), moment).offsetFromUtc() / 60,
    };
}

} // namespace

std::unique_ptr<icu::TimeZone> timeZone(const icu::UnicodeString &id)
{
    std::unique_ptr<icu::TimeZone> zone(icu::TimeZone::createTimeZone(id));
    if (*zone == icu::TimeZone::getUnknown()) {
        qCWarning(lcTimeZone) << "ICU does not know the time zone" << toUtf8(id).c_str();
    }
    return zone;
}

QDateTime civil(const icu::TimeZone &zone, qint64 moment)
{
    UErrorCode status = U_ZERO_ERROR;
    std::int32_t raw = 0;
    std::int32_t summer = 0;
    zone.getOffset(static_cast<UDate>(moment), false, raw, summer, status);
    if (U_FAILURE(status)) {
        qCCritical(lcTimeZone) << "no offset from UTC:" << u_errorName(status);
        raw = summer = 0;
    }
    return QDateTime::fromMSecsSinceEpoch(moment,
                                          QTimeZone::fromSecondsAheadOfUtc((raw + summer) / 1000));
}

rust::String canonicalTimeZone(rust::Str id)
{
    const icu::UnicodeString given = fromRust(id);
    const icu::UnicodeString known = canonical(given);
    return toUtf8(known.isEmpty() ? given : known);
}

CivilTime civilTime(rust::Str zone, std::int64_t moment)
{
    const QDateTime at = civil(*timeZone(fromRust(zone)), moment);
    const QDate date = at.date();
    const QTime time = at.time();
    return CivilTime {
        .year = date.year(),
        .month = static_cast<std::uint8_t>(date.month()),
        .day = static_cast<std::uint8_t>(date.day()),
        .hour = static_cast<std::uint8_t>(time.hour()),
        .minute = static_cast<std::uint8_t>(time.minute()),
        .second = static_cast<std::uint8_t>(time.second()),
    };
}

std::int64_t moment(rust::Str zone, CivilTime civil)
{
    const QDate date(civil.year, civil.month, civil.day);
    const QTime time(civil.hour, civil.minute, civil.second);
    if (!date.isValid() || !time.isValid()) {
        throw std::invalid_argument("no such date or time");
    }
    const std::unique_ptr<icu::TimeZone> known = timeZone(fromRust(zone));
    const auto *rules = dynamic_cast<const icu::BasicTimeZone *>(known.get());
    if (!rules) {
        throw std::runtime_error("a time zone without rules");
    }
    const qint64 local = QDateTime(date, time, QTimeZone::UTC).toMSecsSinceEpoch();
    UErrorCode status = U_ZERO_ERROR;
    std::int32_t raw = 0;
    std::int32_t summer = 0;
    rules->getOffsetFromLocal(static_cast<UDate>(local), UCAL_TZ_LOCAL_FORMER,
                              UCAL_TZ_LOCAL_FORMER, raw, summer, status);
    check(status, "no offset from UTC");
    return local - raw - summer;
}

City city(rust::Str locale, rust::Str zone, std::int64_t moment)
{
    const icu::UnicodeString id = fromRust(zone);
    return cityOf(id, cityName(*namesIn(localeOf(locale)), id), moment);
}

rust::Vec<City> cities(rust::Str locale, rust::Slice<const rust::String> zones,
                       std::int64_t moment)
{
    const icu::Locale in = localeOf(locale);
    const std::unique_ptr<icu::TimeZoneNames> names = namesIn(in);
    UErrorCode status = U_ZERO_ERROR;
    const std::unique_ptr<icu::Collator> order(icu::Collator::createInstance(in, status));
    check(status, "no order of names");

    std::vector<std::pair<icu::UnicodeString, icu::UnicodeString>> named;
    named.reserve(zones.size());
    for (const rust::String &zone : zones) {
        icu::UnicodeString id = fromRust(zone);
        if (!canonical(id).isEmpty()) {
            icu::UnicodeString name = cityName(*names, id);
            named.emplace_back(std::move(name), std::move(id));
        }
    }
    std::sort(named.begin(), named.end(), [&](const auto &one, const auto &other) {
        return order->compare(one.first, other.first, status) == UCOL_LESS;
    });
    check(status, "no order of names");

    rust::Vec<City> sorted;
    sorted.reserve(named.size());
    for (const auto &[name, id] : named) {
        sorted.push_back(cityOf(id, name, moment));
    }
    return sorted;
}

} // namespace hearth
