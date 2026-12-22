# SPDX-License-Identifier: GPL-2.0-or-later

import configparser
import logging
import os
import tempfile
import types
import unittest
from unittest import mock

from openrazer_daemon.daemon import RazerDaemon
from openrazer_daemon.device import DeviceCollection

SERIAL = 'PM0000000000001'
CABLE = '0003:1532:00AF.0011'
CABLE_2 = '0003:1532:00AF.0014'
RECEIVER = '0003:1532:00B0.0001'
RECEIVER_2 = '0003:1532:00B0.0004'


class FakeDevice:
    METHODS = []
    ZONES = []
    registered = []

    def __init__(self, device_path, additional_interfaces, **_):
        with open(os.path.join(device_path, 'device_serial')) as serial_file:
            self.serial = serial_file.read() or 'UNKNOWN_153200B0_0000'
        # D-Bus refuses a second object with the same path
        assert self.serial not in self.registered
        self.registered.append(self.serial)
        self.storage_name = self.serial
        self.additional_interfaces = list(additional_interfaces or [])

    @classmethod
    def match(cls, name, path):
        return cls.PID in name and 'device_type' in os.listdir(path)

    def get_serial(self):
        return self.serial

    def register_parent(self, parent):
        pass

    def close(self):
        pass

    def remove_from_connection(self):
        self.registered.remove(self.serial)


class RazerMouseWired(FakeDevice):
    PID = ':00AF.'


class RazerMouseWireless(FakeDevice):
    PID = ':00B0.'


class ReceiverAndCableTest(unittest.TestCase):
    def setUp(self):
        FakeDevice.registered.clear()
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = folder.name
        self.hid = {}

        daemon = RazerDaemon.__new__(RazerDaemon)
        daemon.logger = logging.getLogger('test')
        daemon._test_dir = None
        daemon._config = None
        daemon._persistence = configparser.ConfigParser()
        daemon._persistence_file = None
        daemon._unknown_serial_counter = {}
        daemon._idle_receivers = set()
        daemon._reload_thread = None
        daemon._collecting_udev = False
        daemon._razer_devices = DeviceCollection()
        daemon._device_classes = [RazerMouseWireless, RazerMouseWired]
        daemon._udev_context = types.SimpleNamespace(list_devices=lambda subsystem: list(self.hid.values()))
        daemon.device_added = mock.Mock()
        daemon.device_removed = mock.Mock()
        self.daemon = daemon

        for target in ('openrazer_daemon.daemon.time.sleep', 'openrazer_daemon.daemon.threading.Thread'):
            patcher = mock.patch(target)
            patcher.start()
            self.addCleanup(patcher.stop)
        patcher = mock.patch('openrazer_daemon.daemon.grp.getgrgid', return_value=['plugdev'])
        patcher.start()
        self.addCleanup(patcher.stop)

    def plug(self, *names, serial=SERIAL):
        for name in names:
            path = os.path.join(self.folder, name)
            os.makedirs(path, exist_ok=True)
            for file_name, text in (('device_type', 'mouse'), ('device_serial', serial)):
                with open(os.path.join(path, file_name), 'w') as file:
                    file.write(text)
            self.hid[name] = types.SimpleNamespace(sys_name=name, sys_path=path)

    def hotplug(self, *names):
        self.plug(*names)
        for name in sorted(names, reverse=True):
            self.daemon._add_device(self.hid[name])

    def unplug(self, *names):
        devices = [self.hid.pop(name) for name in names]
        for device in devices:
            self.daemon._remove_device(device)

    def loaded(self):
        return {device.device_id: device.serial for device in self.daemon._razer_devices}

    def test_cable_takes_over_and_receiver_returns(self):
        self.plug(RECEIVER, RECEIVER_2)
        self.daemon._load_devices()
        self.assertEqual(self.loaded(), {RECEIVER: SERIAL})

        self.hotplug(CABLE, CABLE_2)
        self.assertEqual(self.loaded(), {CABLE_2: SERIAL})

        self.unplug(CABLE, CABLE_2)
        self.assertEqual(self.loaded(), {})
        self.daemon._reload_receivers()
        self.assertEqual(self.loaded(), {RECEIVER: SERIAL})
        self.assertEqual(self.daemon._idle_receivers, set())

    def test_start_with_both_uses_the_cable(self):
        self.plug(RECEIVER, RECEIVER_2, serial='')
        self.plug(CABLE, CABLE_2)
        self.daemon._load_devices()
        self.assertEqual(self.loaded(), {CABLE: SERIAL})

    def test_receiver_plugged_in_while_on_cable_waits(self):
        self.hotplug(CABLE, CABLE_2)
        self.hotplug(RECEIVER, RECEIVER_2)
        self.assertEqual(self.loaded(), {CABLE_2: SERIAL})

    def test_sleeping_receiver_is_replaced_by_the_cable(self):
        self.plug(RECEIVER, serial='')
        self.daemon._load_devices()
        self.hotplug(CABLE)
        self.assertEqual(self.loaded(), {CABLE: SERIAL})

    def test_second_mouse_of_the_same_model_stays(self):
        self.plug(RECEIVER, serial='PM0000000000002')
        self.daemon._load_devices()
        self.hotplug(CABLE)
        self.assertEqual(self.loaded(), {RECEIVER: 'PM0000000000002', CABLE: SERIAL})


if __name__ == '__main__':
    unittest.main()
