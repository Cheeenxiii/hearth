#!/usr/bin/env python3
"""A Bluetooth gamepad in pairing mode, for the wireless scenario.

QEMU connects the guest's second serial port to this program, where Bumble emulates a
Bluetooth adapter and a low-energy gamepad within its range, which pairs as gamepads do:
without a code. Once paired, its B button is pressed again and again, as by a player whom
the console asks to press a button.

Usage: gamepad.py <Unix socket to create for the serial port>
"""

import asyncio
import sys

from bumble import gatt, hci
from bumble.controller import Controller
from bumble.core import AdvertisingData
from bumble.device import Device, DeviceConfiguration
from bumble.link import LocalLink
from bumble.pairing import PairingConfig
from bumble.transport import open_transport

NAME = "Hearth Test Gamepad"
ADAPTER_ADDRESS = hci.Address(
    "00:1B:DC:00:00:01", hci.Address.PUBLIC_DEVICE_ADDRESS
)
GAMEPAD_ADDRESS = hci.Address("F0:F1:F2:F3:F4:F5")

# Limited discoverable mode, low energy only: how a gamepad advertises while its
# pairing button is held.
PAIRING_MODE = 0x05
APPEARANCE_GAMEPAD = 0x03C4

# Report 1: 16 buttons, then two sticks of 8 bits an axis.
REPORT_MAP = bytes.fromhex(
    "05010905a1018501"
    "050919012910150025017501951081020501"
    "0930093109330934150026ff00750895048102c0"
)
RELEASED = bytes([0, 0, 0x80, 0x80, 0x80, 0x80])
B_PRESSED = bytes([2, 0, 0x80, 0x80, 0x80, 0x80])
PRESS_SECONDS = 0.1
BETWEEN_PRESSES_SECONDS = 2


class Link(LocalLink):
    """Sends data from the address of its connection.

    Bumble 0.0.236 always sends from the random address of the sender, so nothing that a
    central connected with its public address sends arrives.
    """

    def send_acl_data(self, sender_controller, destination_address, transport, data):
        connection = sender_controller.le_connections.get(destination_address)
        receiver = self.find_le_controller(destination_address)
        if connection and receiver:
            asyncio.get_running_loop().call_soon(
                receiver.on_link_acl_data, connection.self_address, transport, data
            )


class Adapter(Controller):
    """Reports a connection by the event that Linux waits for.

    Bumble 0.0.236 always sends the older event, even to a host that asks for the enhanced one,
    as Linux does of an adapter with extended advertising. Linux then holds its next commands
    for 20 s, with the connection half set up.
    """

    def send_hci_packet(self, packet):
        if isinstance(packet, hci.HCI_LE_Connection_Complete_Event):
            packet = hci.HCI_LE_Enhanced_Connection_Complete_Event(
                status=packet.status,
                connection_handle=packet.connection_handle,
                role=packet.role,
                peer_address_type=packet.peer_address_type,
                peer_address=packet.peer_address,
                local_resolvable_private_address=hci.Address.ANY_RANDOM,
                peer_resolvable_private_address=hci.Address.ANY_RANDOM,
                connection_interval=packet.connection_interval,
                peripheral_latency=packet.peripheral_latency,
                supervision_timeout=packet.supervision_timeout,
                central_clock_accuracy=packet.central_clock_accuracy,
            )
        super().send_hci_packet(packet)


def characteristic(uuid, value, properties=gatt.Characteristic.Properties.READ,
                   permissions=gatt.Characteristic.READABLE, descriptors=()):
    return gatt.Characteristic(uuid, properties, permissions, value, descriptors)


async def main(socket):
    transport = await open_transport(f"unix-server:{socket}")
    link = Link()
    Adapter(
        "console",
        host_source=transport.source,
        host_sink=transport.sink,
        link=link,
        public_address=ADAPTER_ADDRESS,
    )
    radio = Controller("gamepad", link=link)
    gamepad = Device.from_config_with_hci(
        DeviceConfiguration(name=NAME, address=GAMEPAD_ADDRESS), radio, radio
    )
    gamepad.pairing_config_factory = lambda _: PairingConfig(mitm=False)

    encrypted = gatt.Characteristic.READ_REQUIRES_ENCRYPTION
    report = characteristic(
        gatt.GATT_REPORT_CHARACTERISTIC,
        RELEASED,
        gatt.Characteristic.Properties.READ | gatt.Characteristic.Properties.NOTIFY,
        encrypted,
        [gatt.Descriptor(gatt.GATT_REPORT_REFERENCE_DESCRIPTOR,
                         gatt.Descriptor.READABLE, bytes([1, 1]))],
    )
    gamepad.add_services([
        gatt.Service(gatt.GATT_DEVICE_INFORMATION_SERVICE, [
            characteristic(gatt.GATT_PNP_ID_CHARACTERISTIC,
                           bytes.fromhex("025e04130b0105")),
        ]),
        gatt.Service(gatt.GATT_HUMAN_INTERFACE_DEVICE_SERVICE, [
            characteristic(gatt.GATT_HID_INFORMATION_CHARACTERISTIC,
                           bytes.fromhex("11010003")),
            characteristic(gatt.GATT_REPORT_MAP_CHARACTERISTIC, REPORT_MAP,
                           permissions=encrypted),
            report,
        ]),
    ])
    gamepad.advertising_data = bytes(AdvertisingData([
        (AdvertisingData.FLAGS, bytes([PAIRING_MODE])),
        (AdvertisingData.COMPLETE_LOCAL_NAME, NAME.encode()),
        (AdvertisingData.APPEARANCE, APPEARANCE_GAMEPAD.to_bytes(2, "little")),
        (AdvertisingData.INCOMPLETE_LIST_OF_16_BIT_SERVICE_CLASS_UUIDS,
         bytes(gatt.GATT_HUMAN_INTERFACE_DEVICE_SERVICE)),
    ]))
    gamepad.on("connection", watch)
    await gamepad.power_on()
    await gamepad.start_advertising(auto_restart=True)
    print("in pairing mode", flush=True)
    presses = asyncio.create_task(press(gamepad, report))
    await transport.source.terminated
    presses.cancel()


async def press(gamepad, report):
    while True:
        for state, seconds in ((B_PRESSED, PRESS_SECONDS), (RELEASED, BETWEEN_PRESSES_SECONDS)):
            await gamepad.notify_subscribers(report, state)
            await asyncio.sleep(seconds)


def watch(connection):
    print("connected", flush=True)
    connection.on("pairing", lambda _: print("paired", flush=True))
    connection.on("pairing_failure", lambda reason: print(f"pairing failed: {reason}", flush=True))
    connection.on("disconnection", lambda reason: print(f"disconnected: {reason}", flush=True))


asyncio.run(main(sys.argv[1]))
