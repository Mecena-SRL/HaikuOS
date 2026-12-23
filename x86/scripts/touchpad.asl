// Per scripts/test-touchpad.sh: due touchpad I2C-HID su controller che QEMU non ha, e uno assente.
DefinitionBlock ("", "SSDT", 2, "HAIKU", "TOUCHPAD", 1)
{
    Scope (\_SB)
    {
        Device (HI2C)
        {
            Name (_HID, "AMDI0010")
            Name (_CRS, ResourceTemplate () { Memory32Fixed (ReadWrite, 0xFEDC5000, 0x00001000) })
            Device (TPD0)
            {
                Name (_HID, "XXXX0000")
                Name (_CID, "PNP0C50")
                Name (HID2, Zero)
                Method (_INI) { HID2 = 0x20 _HID = "SYNA7DAB" }
                Method (_STA) { If (HID2) { Return (0x0F) } Return (Zero) }
                Name (_CRS, ResourceTemplate ()
                {
                    I2cSerialBusV2 (0x002C, ControllerInitiated, 0x00061A80, AddressingMode7Bit, "\\_SB.HI2C", 0x00, ResourceConsumer, , Exclusive)
                })
                Method (_DSM, 4)
                {
                    If ((Arg0 == ToUUID ("3cdff6f7-4267-4555-ad05-b30a3d8938de"))) { Return (HID2) }
                    Return (Buffer (One) { 0x00 })
                }
            }
            Device (TPDX)
            {
                Name (_HID, "ELAN0501")
                Name (_CID, EisaId ("PNP0C50"))
                Name (_STA, Zero)
            }
        }
        Device (HI2P)
        {
            Name (_ADR, 0x00150001)
            Device (TPD0)
            {
                Name (_HID, "ELAN0502")
                Name (_CID, EisaId ("PNP0C50"))
                Name (_CRS, ResourceTemplate ()
                {
                    I2cSerialBusV2 (0x0015, ControllerInitiated, 0x00061A80, AddressingMode7Bit, "^^HI2P", 0x00, ResourceConsumer, , Exclusive)
                })
            }
        }
    }
}
