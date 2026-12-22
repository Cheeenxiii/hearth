#include "hearth-shell/language.h"

#include <unicode/dtptngen.h>
#include <unicode/locdspnm.h>
#include <unicode/locid.h>

#include <memory>
#include <stdexcept>
#include <string>

namespace hearth {

namespace {

void check(UErrorCode status, const char *what)
{
    if (U_FAILURE(status)) {
        throw std::runtime_error(std::string(what) + ": " + u_errorName(status));
    }
}

} // namespace

rust::String languageName(rust::Str locale)
{
    const icu::Locale own(std::string(locale).c_str());
    UDisplayContext contexts[] = { UDISPCTX_CAPITALIZATION_FOR_UI_LIST_OR_MENU };
    const std::unique_ptr<icu::LocaleDisplayNames> names(
        icu::LocaleDisplayNames::createInstance(own, contexts, 1));
    if (!names) {
        throw std::runtime_error("no language names");
    }
    icu::UnicodeString name;
    names->languageDisplayName(own.getLanguage(), name);
    std::string utf8;
    name.toUTF8String(utf8);
    return rust::String(utf8);
}

bool twelveHourClock(rust::Str locale)
{
    UErrorCode status = U_ZERO_ERROR;
    const std::unique_ptr<icu::DateTimePatternGenerator> generator(
        icu::DateTimePatternGenerator::createInstance(icu::Locale(std::string(locale).c_str()),
                                                      status));
    check(status, "no date patterns");
    const UDateFormatHourCycle cycle = generator->getDefaultHourCycle(status);
    check(status, "no hour cycle");
    return cycle == UDAT_HOUR_CYCLE_11 || cycle == UDAT_HOUR_CYCLE_12;
}

} // namespace hearth
