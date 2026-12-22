#include "hearth-shell/cpp/drive_covers.h"

#include <QtCore/QBuffer>
#include <QtGui/QImageReader>

#include <utility>

namespace hearth {

DriveCovers::DriveCovers(::rust::Box<Finds> finds)
    : QQuickImageProvider(QQuickImageProvider::Image)
    , m_finds(std::move(finds))
{
}

QImage DriveCovers::requestImage(const QString &id, QSize *size, const QSize &requestedSize)
{
    const ::rust::Vec<std::uint8_t> file =
        m_finds->cover(id.section(u'/', 0, 0).toUInt(), id.section(u'/', 1, 1).toUInt());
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
