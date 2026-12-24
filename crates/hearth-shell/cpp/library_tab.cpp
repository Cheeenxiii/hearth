#include "hearth-shell/library_tab.h"

namespace hearth {

void LibraryTab::setApps(bool apps)
{
    if (apps == m_apps)
        return;
    m_apps = apps;
    invalidate();
    Q_EMIT appsChanged();
}

bool LibraryTab::filterAcceptsRow(int row, const QModelIndex &parent) const
{
    const auto *titles = sourceModel();
    const int app = titles->roleNames().key("app");
    return titles->index(row, 0, parent).data(app).toBool() == m_apps;
}

} // namespace hearth
