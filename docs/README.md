# Documentation

New to Hearth? The [README](../README.md) shows what it is and how far along it is. This page leads to the rest.

## I want to understand how Hearth works

| Read | To learn |
|---|---|
| [Architecture](../ARCHITECTURE.md) | The components, what each is responsible for, and how they talk to each other |
| [Milestones](../ARCHITECTURE.md#milestones) | What is built in which order, and what each step must prove |
| [Unproven until real hardware](../ARCHITECTURE.md#unproven-until-real-hardware) | What tests in virtual machines cannot show |
| [Decision records](adr/README.md) | Why each structural choice was made, and what was rejected |

A few records explain most of the project: [offline first](adr/0020-offline-first-and-player-engines.md), [a compositor of our own](adr/0006-in-house-smithay-compositor.md), [a verified system in two slots](adr/0027-verified-system-in-two-slots.md), [one core per system](adr/0022-libretro-cores.md) and [Windows games](adr/0032-windows-games-through-proton.md).

## I want to see how it looks and behaves

| Read | To learn |
|---|---|
| [Experience](design/experience.md) | The principles, the screens and what the player can do from each |
| [Navigation](design/navigation.md) | How a controller moves through the interface |
| [Design system](design/design-system.md) | Colours, type, spacing, components, motion and sound |
| [All design documents](design/README.md) | Every screen, notice and state, and the questions still open |

## I want a service that keeps my saves and games

| Read | To learn |
|---|---|
| [Home service](home-service.md) | How to install the optional service of a home on a machine that is always on. It cannot be paired with a console yet |

## I want to work on it

| Read | To learn |
|---|---|
| [Contributing](../CONTRIBUTING.md) | How to build Hearth, test it and propose a change |
| [Working rules](../AGENTS.md) | The principles and conventions every change follows, and the full list of checks |
| [Interfaces](../protocols/README.md) | The protocols between the components |
| [Engine manifests](../protocols/engine-manifest.md) | How a program that runs games is described and isolated |
| [Hardware twins](../tests/twins/README.md) | How the virtual machines stand in for real devices |
| [Making a release](releasing.md) | How a version is prepared, signed and published |
| [Real-hardware log](hardware-log.md) | Sessions on real machines: none so far |
