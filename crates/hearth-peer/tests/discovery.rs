//! Devices that find each other by what they announce on the network.

mod home;

use hearth_peer::{DeviceKind, Event};
use home::{Member, TestResult, introduce};

/// An interface that carries multicast is needed, which a machine that builds may lack.
#[tokio::test]
#[ignore = "needs a network with multicast"]
async fn devices_find_each_other_and_only_then_pair() -> TestResult {
    let mut one = Member::off("One", DeviceKind::Console)?.announced();
    let mut other = Member::off("Other", DeviceKind::Console)?.announced();
    one.start().await?;
    other.start().await?;
    one.node()?.open_pairing();
    other.node()?.open_pairing();
    let id = one
        .wait_for("the other console", |event| match event {
            Event::Candidates(all) => all.iter().find(|it| it.name == "Other").map(|it| it.id),
            _ => None,
        })
        .await?;
    one.node()?.pair(id);
    assert_eq!(one.wait_digits().await?.0, other.wait_digits().await?.0);
    one.node()?.close_pairing();
    other.node()?.close_pairing();

    // Those of a home find each other again wherever they are.
    introduce(&one, &other)?;
    let (one_id, other_id) = (one.id(), other.id());
    one.wait_online(&other_id).await?;
    other.wait_online(&one_id).await?;
    other.stop().await;
    one.wait_offline(&other_id).await?;
    one.stop().await;
    one.start().await?;
    other.start().await?;
    one.wait_online(&other_id).await?;
    Ok(())
}
