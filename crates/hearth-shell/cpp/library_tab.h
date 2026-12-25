#pragma once

#include <QtCore/QHash>
#include <QtCore/QList>
#include <QtCore/QSortFilterProxyModel>
#include <QtQml/qqmlregistration.h>

namespace hearth {

// The titles of the shell that `order` lists by their role "game", in that
// order.
class LibraryTab : public QSortFilterProxyModel
{
    Q_OBJECT
    QML_ELEMENT
    Q_PROPERTY(QList<int> order READ order WRITE setOrder NOTIFY orderChanged)

public:
    explicit LibraryTab(QObject *parent = nullptr);

    QList<int> order() const { return m_order; }
    void setOrder(const QList<int> &order);
    void setSourceModel(QAbstractItemModel *model) override;

Q_SIGNALS:
    void orderChanged();

protected:
    bool filterAcceptsRow(int row, const QModelIndex &parent) const override;
    bool lessThan(const QModelIndex &left, const QModelIndex &right) const override;

private:
    // The place of a title in the order; -1 for one that is not in it.
    qsizetype place(const QModelIndex &title) const;

    QList<int> m_order;
    QHash<int, qsizetype> m_places;
    // The role "game" of the source.
    int m_game = 0;
};

} // namespace hearth
