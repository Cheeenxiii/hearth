#pragma once

#include <QtCore/QSortFilterProxyModel>
#include <QtQml/qqmlregistration.h>

namespace hearth {

// The titles of the shell that are games, or those that are apps, by their
// role "app".
class LibraryTab : public QSortFilterProxyModel
{
    Q_OBJECT
    QML_ELEMENT
    Q_PROPERTY(bool apps READ apps WRITE setApps NOTIFY appsChanged)

public:
    using QSortFilterProxyModel::QSortFilterProxyModel;

    bool apps() const { return m_apps; }
    void setApps(bool apps);

Q_SIGNALS:
    void appsChanged();

protected:
    bool filterAcceptsRow(int row, const QModelIndex &parent) const override;

private:
    bool m_apps = false;
};

} // namespace hearth
