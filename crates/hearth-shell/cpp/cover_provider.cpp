#include "hearth-shell/cover_provider.h"

#include <QtCore/QBuffer>
#include <QtGui/QImageReader>

#include <cstddef>
#include <utility>

namespace hearth {

CoverProvider::CoverProvider(::rust::Box<Covers> covers)
    : QQuickImageProvider(QQuickImageProvider::Image)
    , m_covers(std::move(covers))
{
}

QImage CoverProvider::requestImage(const QString &id, QSize *size, const QSize &requestedSize)
{
    const QByteArray name = id.toUtf8();
    const ::rust::Vec<std::uint8_t> file =
        m_covers->file(::rust::Str(name.constData(), static_cast<std::size_t>(name.size())));
    QByteArray bytes = QByteArray::fromRawData(reinterpret_cast<const char *>(file.data()),
                                               static_cast<qsizetype>(file.size()));
    QBuffer buffer(&bytes);
    QImageReader reader(&buffer);
    const QSize natural = reader.size();
    if (size) {
        *size = natural;
    }
    // Decoded no larger than needed to fill the size asked for.
    if (natural.isValid() && requestedSize.width() > 0 && requestedSize.height() > 0) {
        const QSize filling = natural.scaled(requestedSize, Qt::KeepAspectRatioByExpanding);
        if (filling.width() < natural.width()) {
            reader.setScaledSize(filling);
        }
    }
    return reader.read();
}

} // namespace hearth
