// Touchpad I2C-HID come nei portatili: a sinistra come li dichiara Intel (controller PCI, nomi decisi
// da _INI secondo _OSI e una regione in RAM), a destra come AMD (controller AMDI0010 con registri fissi).
DefinitionBlock ("", "DSDT", 2, "HAIKU", "PADTEST", 1)
{
    Name (OSYS, 0x07D0)
    OperationRegion (GNVS, SystemMemory, 0x1000, 0x10)
    Field (GNVS, AnyAcc, NoLock, Preserve)
    {
        TPTY,   8,
        TPAD,   16,
        TPSP,   8
    }
    Scope (\_SB)
    {
        Device (PCI0)
        {
            Name (_HID, EisaId ("PNP0A08"))
            Method (_INI, 0, NotSerialized)
            {
                If (CondRefOf (\_OSI))
                {
                    If (_OSI ("Windows 2012")) { OSYS = 0x07DC }
                    If (_OSI ("Windows 2015")) { OSYS = 0x07DF }
                }
            }
            Device (I2C1)
            {
                Name (_ADR, 0x00150001)
                Method (FMCN, 0, NotSerialized)
                {
                    Return (Package (0x03) { 0x0080, 0x00A0, 0x1E })
                }
                Method (_PS0, 0, Serialized) { PWRD = One }
                Name (PWRD, Zero)
                Device (TPD0)
                {
                    Name (HID2, Zero)
                    Name (SBFB, ResourceTemplate ()
                    {
                        I2cSerialBusV2 (0x002C, ControllerInitiated, 0x00061A80, AddressingMode7Bit,
                            "\\_SB.PCI0.I2C1", 0x00, ResourceConsumer, _Y01, Exclusive)
                    })
                    Name (SBFG, ResourceTemplate ()
                    {
                        GpioInt (Level, ActiveLow, ExclusiveAndWake, PullDefault, 0x0000, "\\_SB.GPI0", 0x00, ResourceConsumer, ,)
                        { 0x0055 }
                    })
                    CreateWordField (SBFB, \_SB.PCI0.I2C1.TPD0._Y01._ADR, BADR)
                    CreateDWordField (SBFB, \_SB.PCI0.I2C1.TPD0._Y01._SPE, SPED)
                    Name (_HID, "XXXX0000")
                    Name (_CID, "PNP0C50")
                    Name (_S0W, 0x03)
                    Method (_INI, 0, NotSerialized)
                    {
                        If ((OSYS < 0x07DC)) { Return (Zero) }
                        If ((TPTY == 0x05))
                        {
                            _HID = "ELAN0501"
                            HID2 = One
                            BADR = TPAD
                            If ((TPSP == One)) { SPED = 0x000F4240 }
                        }
                    }
                    Method (_STA, 0, NotSerialized)
                    {
                        If (((TPTY != Zero) && (HID2 != Zero))) { Return (0x0F) }
                        Return (Zero)
                    }
                    Method (_DSM, 4, Serialized)
                    {
                        If ((Arg0 == ToUUID ("3cdff6f7-4267-4555-ad05-b30a3d8938de")))
                        {
                            Switch (ToInteger (Arg2))
                            {
                                Case (Zero)
                                {
                                    If ((Arg1 == One)) { Return (Buffer (One) { 0x03 }) }
                                    Return (Buffer (One) { 0x00 })
                                }
                                Case (One) { Return (HID2) }
                            }
                        }
                        Return (Buffer (One) { 0x00 })
                    }
                    Method (_CRS, 0, NotSerialized)
                    {
                        Return (ConcatenateResTemplate (SBFB, SBFG))
                    }
                }
            }
            Device (I2C2)
            {
                Name (_ADR, 0x00150002)
                Name (_STA, Zero)
                Device (TPL1)
                {
                    Name (_HID, "WACF0001")
                    Name (_CID, "PNP0C50")
                }
            }
        }
        PowerResource (PTPL, 0x00, 0x0000)
        {
            Name (PON, Zero)
            Method (_STA, 0) { Return (PON) }
            Method (_ON, 0) { PON++ }
            Method (_OFF, 0) { PON = Zero }
        }
        Device (I2CD)
        {
            Name (_HID, "AMDI0010")
            Name (_UID, 0x03)
            Name (_CRS, ResourceTemplate ()
            {
                IRQ (Edge, ActiveHigh, Exclusive, ) {6}
                Memory32Fixed (ReadWrite, 0xFEDC5000, 0x00001000)
            })
            Device (TPDD)
            {
                Name (_HID, EisaId ("SYN2B33"))
                Name (_CID, Package () { "SYNA7DAB", EisaId ("PNP0C50") })
                Name (_PR0, Package () { \_SB.PTPL })
                Name (_CRS, ResourceTemplate ()
                {
                    I2cSerialBusV2 (0x0015, ControllerInitiated, 0x00061A80, AddressingMode7Bit, "^^I2CD", 0x00, ResourceConsumer, , Exclusive)
                    GpioInt (Level, ActiveLow, ExclusiveAndWake, PullUp, 0x0000, "\\_SB.GPIO", 0x00, ResourceConsumer, ,) { 0x0009 }
                })
                Method (_DSM, 4, NotSerialized)
                {
                    If ((Arg0 == Buffer (0x10) { 0xF7, 0xF6, 0xDF, 0x3C, 0x67, 0x42, 0x55, 0x45, 0xAD, 0x05, 0xB3, 0x0A, 0x3D, 0x89, 0x38, 0xDE }))
                    {
                        If ((Arg2 == Zero)) { Return (Buffer (One) { 0x03 }) }
                        If ((Arg2 == One)) { Return (0x20) }
                    }
                    Return (Buffer (One) { 0x00 })
                }
            }
        }
    }
}
