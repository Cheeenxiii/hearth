#!/usr/bin/env python3
"""A Bluetooth gamepad and headphones in pairing mode, for the wireless scenario.

QEMU connects a USB serial converter of the guest to this program, where Bumble emulates a
Bluetooth adapter and what is within its range: a low-energy gamepad and classic
headphones, which pair as such devices do, without a code. Once paired, the gamepad's B
button is pressed again and again, as by a player whom the console asks to press a button.
The headphones tell when sound reaches them.

Usage: bluetooth.py <Unix socket to create for the converter>
"""

import asyncio
import sys

from bumble import a2dp, avdtp, gatt, hci
from bumble.controller import Controller
from bumble.core import AdvertisingData, DeviceClass, PhysicalTransport
from bumble.device import Device, DeviceConfiguration
from bumble.link import LocalLink
from bumble.pairing import PairingConfig
from bumble.transport import open_transport

GAMEPAD_NAME = "Hearth Test Gamepad"
HEADPHONES_NAME = "Hearth Test Headphones"
ADAPTER_ADDRESS = hci.Address(
    "00:1B:DC:00:00:01", hci.Address.PUBLIC_DEVICE_ADDRESS
)
GAMEPAD_ADDRESS = hci.Address("F0:F1:F2:F3:F4:F5")
HEADPHONES_ADDRESS = hci.Address(
    "00:1B:DC:00:00:02", hci.Address.PUBLIC_DEVICE_ADDRESS
)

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
HEADPHONES_CLASS = DeviceClass.pack_class_of_device(
    DeviceClass.AUDIO_SERVICE_CLASS | DeviceClass.RENDERING_SERVICE_CLASS,
    DeviceClass.AUDIO_VIDEO_MAJOR_DEVICE_CLASS,
    DeviceClass.AUDIO_VIDEO_HEADPHONES_MINOR_DEVICE_CLASS,
)
HEADPHONES_NAMED = bytes(
    AdvertisingData([(AdvertisingData.COMPLETE_LOCAL_NAME, HEADPHONES_NAME.encode())])
)
INQUIRY_SCAN = 0x01
INQUIRY_UNIT_SECONDS = 1.28

# What the headphones play: SBC in joint stereo, whose silence `take_sound` can tell.
SBC = a2dp.SbcMediaCodecInformation
SBC_CAPABILITIES = avdtp.MediaCodecCapabilities(
    media_type=avdtp.AVDTP_AUDIO_MEDIA_TYPE,
    media_codec_type=a2dp.A2DP_SBC_CODEC_TYPE,
    media_codec_information=SBC(
        sampling_frequency=SBC.SamplingFrequency.SF_48000
        | SBC.SamplingFrequency.SF_44100,
        channel_mode=SBC.ChannelMode.JOINT_STEREO,
        block_length=SBC.BlockLength.BL_16,
        subbands=SBC.Subbands.S_8,
        allocation_method=SBC.AllocationMethod.LOUDNESS,
        minimum_bitpool_value=2,
        maximum_bitpool_value=53,
    ),
)

PRESS_SECONDS = 0.1
BETWEEN_PRESSES_SECONDS = 2


# What Linux sets and reads in a classic adapter, which Bumble 0.0.236 does not know.
DONE = hci.HCI_StatusReturnParameters(hci.HCI_ErrorCode.SUCCESS)
ANSWERS = {
    hci.HCI_Read_Voice_Setting_Command: hci.HCI_Read_Voice_Setting_ReturnParameters(
        hci.HCI_ErrorCode.SUCCESS, voice_setting=0x0060
    ),
    hci.HCI_Read_Number_Of_Supported_IAC_Command: (
        hci.HCI_Read_Number_Of_Supported_IAC_ReturnParameters(
            hci.HCI_ErrorCode.SUCCESS, num_support_iac=1
        )
    ),
    hci.HCI_Read_Current_IAC_LAP_Command: hci.HCI_Read_Current_IAC_LAP_ReturnParameters(
        hci.HCI_ErrorCode.SUCCESS, num_support_iac=1, iac_lap=bytes.fromhex("338b9e")
    ),
    hci.HCI_Set_Event_Filter_Command: DONE,
    hci.HCI_Write_Connection_Accept_Timeout_Command: DONE,
    hci.HCI_Write_Default_Link_Policy_Settings_Command: DONE,
    hci.HCI_Write_Inquiry_Mode_Command: DONE,
    hci.HCI_Write_Authentication_Enable_Command: DONE,
    hci.HCI_Read_Page_Scan_Activity_Command: hci.HCI_Read_Page_Scan_Activity_ReturnParameters(
        hci.HCI_ErrorCode.SUCCESS, page_scan_interval=0x0800, page_scan_window=0x0012
    ),
    hci.HCI_Read_Page_Scan_Type_Command: hci.HCI_Read_Page_Scan_Type_ReturnParameters(
        hci.HCI_ErrorCode.SUCCESS, page_scan_type=0
    ),
}

# Bumble's controllers are low energy only by default.
CLASSIC_FEATURES = (
    hci.LmpFeatureMask.LE_SUPPORTED_CONTROLLER
    | hci.LmpFeatureMask.EXTENDED_FEATURES
    | hci.LmpFeatureMask.EXTENDED_INQUIRY_RESPONSE
    | hci.LmpFeatureMask.SECURE_SIMPLE_PAIRING_CONTROLLER_SUPPORT
)


class Link(LocalLink):
    """Sends data from the address of its connection.

    Bumble 0.0.236 always sends from the random address of the sender, so nothing that a
    central connected with its public address sends arrives.
    """

    def send_acl_data(self, sender_controller, destination_address, transport, data):
        if transport == PhysicalTransport.BR_EDR:
            super().send_acl_data(sender_controller, destination_address, transport, data)
            return
        connection = sender_controller.le_connections.get(destination_address)
        receiver = self.find_le_controller(destination_address)
        if connection and receiver:
            asyncio.get_running_loop().call_soon(
                receiver.on_link_acl_data, connection.self_address, transport, data
            )


class Adapter(Controller):
    """The console's adapter: finds the headphones, and reports a low-energy connection by the
    event that Linux waits for.

    Bumble 0.0.236 answers no inquiry, encrypts no classic connection, and pairs anew each time
    it is asked to authenticate, whatever key the host kept. It says that the key of a pairing is
    of Secure Connections, which this adapter does not offer. It always sends the older event for
    a low-energy connection, even to a host that asks for the enhanced one, as Linux does of an
    adapter with extended advertising. Linux then holds its next commands for 20 s, with the
    connection half set up.
    """

    lmp_features = CLASSIC_FEATURES
    acl_data_packet_length = 1021
    inquiry = None

    def on_hci_command(self, command):
        return ANSWERS.get(type(command)) or super().on_hci_command(command)

    def on_hci_authentication_requested_command(self, command):
        self._send_hci_command_status(hci.HCI_COMMAND_STATUS_PENDING, command.op_code)
        connection = self.find_classic_connection_by_handle(command.connection_handle)
        self.send_hci_packet(
            hci.HCI_Link_Key_Request_Event(bd_addr=connection.peer_address)
        )

    def on_hci_set_connection_encryption_command(self, command):
        self._send_hci_command_status(hci.HCI_COMMAND_STATUS_PENDING, command.op_code)
        connection = self.find_classic_connection_by_handle(command.connection_handle)
        peer = self.link.find_classic_controller(connection.peer_address)
        ends = [(self, connection), (peer, peer.classic_connections[self.public_address])]
        for controller, end in ends:
            controller.send_hci_packet(
                hci.HCI_Encryption_Change_Event(
                    status=hci.HCI_ErrorCode.SUCCESS,
                    connection_handle=end.handle,
                    encryption_enabled=command.encryption_enable,
                )
            )

    def on_hci_inquiry_command(self, command):
        self._send_hci_command_status(hci.HCI_COMMAND_STATUS_PENDING, command.op_code)
        self.inquiry = asyncio.create_task(
            self.inquire(command.inquiry_length * INQUIRY_UNIT_SECONDS)
        )

    def on_hci_inquiry_cancel_command(self, _command):
        if self.inquiry:
            self.inquiry.cancel()
        return hci.HCI_StatusReturnParameters(hci.HCI_ErrorCode.SUCCESS)

    async def inquire(self, seconds):
        for device in self.link.controllers:
            if device is not self and device.classic_scan_enable & INQUIRY_SCAN:
                self.send_hci_packet(
                    hci.HCI_Extended_Inquiry_Result_Event(
                        num_responses=1,
                        bd_addr=device.public_address,
                        page_scan_repetition_mode=0,
                        reserved=0,
                        class_of_device=HEADPHONES_CLASS,
                        clock_offset=0,
                        rssi=-40,
                        extended_inquiry_response=HEADPHONES_NAMED.ljust(240, b"\0"),
                    )
                )
        await asyncio.sleep(seconds)
        self.send_hci_packet(hci.HCI_Inquiry_Complete_Event(status=hci.HCI_ErrorCode.SUCCESS))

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
        elif isinstance(packet, hci.HCI_Link_Key_Notification_Event):
            packet.key_type = hci.LinkKeyType.UNAUTHENTICATED_COMBINATION_KEY_GENERATED_FROM_P_192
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
    await power_headphones(link)
    gamepad, report = await power_gamepad(link)
    print("in pairing mode", flush=True)
    presses = asyncio.create_task(press(gamepad, report))
    await transport.source.terminated
    presses.cancel()


async def power_headphones(link):
    """Turns on headphones that any console may pair with, and that take its sound."""
    radio = Controller("headphones", link=link, public_address=HEADPHONES_ADDRESS)
    radio.lmp_features = CLASSIC_FEATURES
    headphones = Device.from_config_with_hci(
        DeviceConfiguration(
            name=HEADPHONES_NAME,
            address=HEADPHONES_ADDRESS,
            class_of_device=HEADPHONES_CLASS,
            le_enabled=False,
            classic_enabled=True,
        ),
        radio,
        radio,
    )
    headphones.pairing_config_factory = lambda _: PairingConfig(mitm=False)
    headphones.sdp_service_records = {
        1: a2dp.make_audio_sink_service_sdp_records(1)
    }
    avdtp.Listener.for_device(headphones).on("connection", take_sound)
    headphones.on("connection", lambda connection: watch(connection, HEADPHONES_NAME))
    await headphones.power_on()
    await headphones.set_discoverable(True)
    await headphones.set_connectable(True)


def take_sound(protocol):
    sink = protocol.add_sink(SBC_CAPABILITIES)
    heard = False

    def hear(packet):
        nonlocal heard
        # After the count of frames, a header of 4 bytes and the joined subbands, the scale
        # factors of the first frame: all are zero in silence.
        if not heard and any(packet.payload[6:14]):
            heard = True
            print(f"{HEADPHONES_NAME}: sound", flush=True)

    sink.on("rtp_packet", hear)


async def power_gamepad(link):
    radio = Controller("gamepad", link=link)
    gamepad = Device.from_config_with_hci(
        DeviceConfiguration(name=GAMEPAD_NAME, address=GAMEPAD_ADDRESS), radio, radio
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
        (AdvertisingData.COMPLETE_LOCAL_NAME, GAMEPAD_NAME.encode()),
        (AdvertisingData.APPEARANCE, APPEARANCE_GAMEPAD.to_bytes(2, "little")),
        (AdvertisingData.INCOMPLETE_LIST_OF_16_BIT_SERVICE_CLASS_UUIDS,
         bytes(gatt.GATT_HUMAN_INTERFACE_DEVICE_SERVICE)),
    ]))
    gamepad.on("connection", lambda connection: watch(connection, GAMEPAD_NAME))
    await gamepad.power_on()
    await gamepad.start_advertising(auto_restart=True)
    return gamepad, report


async def press(gamepad, report):
    while True:
        for state, seconds in ((B_PRESSED, PRESS_SECONDS), (RELEASED, BETWEEN_PRESSES_SECONDS)):
            await gamepad.notify_subscribers(report, state)
            await asyncio.sleep(seconds)


def watch(connection, name):
    def tell(event):
        print(f"{name}: {event}", flush=True)

    tell("connected")
    connection.on("pairing", lambda *_: tell("paired"))
    connection.on("pairing_failure", lambda reason: tell(f"pairing failed: {reason}"))
    connection.on("disconnection", lambda reason: tell(f"disconnected: {reason}"))


asyncio.run(main(sys.argv[1]))
