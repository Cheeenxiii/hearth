#include "hearth-shell/library_tab.h"

namespace hearth {

LibraryTab::LibraryTab(QObject *parent)
    : QSortFilterProxyModel(parent)
{
    sort(0);
}

void LibraryTab::setOrder(const QList<int> &order)
{
    if (order == m_order)
        return;
    m_order = order;
    m_places.clear();
    for (qsizetype place = 0; place < order.size(); ++place)
        m_places.insert(order[place], place);
    invalidate();
    Q_EMIT orderChanged();
}

void LibraryTab::setSourceModel(QAbstractItemModel *model)
{
    m_game = model ? model->roleNames().key("game") : 0;
    QSortFilterProxyModel::setSourceModel(model);
}

bool LibraryTab::filterAcceptsRow(int row, const QModelIndex &parent) const
{
    return place(sourceModel()->index(row, 0, parent)) >= 0;
}

bool LibraryTab::lessThan(const QModelIndex &left, const QModelIndex &right) const
{
    return place(left) < place(right);
}

qsizetype LibraryTab::place(const QModelIndex &title) const
{
    return m_places.value(title.data(m_game).toInt(), -1);
}

} // namespace hearth
