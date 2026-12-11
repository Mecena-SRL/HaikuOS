// Batteria finta per le prove di haiku-aml: EC con campi, mutex, While, pacchetti modificati.
DefinitionBlock ("", "DSDT", 2, "HAIKU", "BATTEST", 1)
{
    Scope (\_SB)
    {
        Device (PCI0)
        {
            Name (_HID, EisaId ("PNP0A08"))
            Device (LPCB)
            {
                Name (_ADR, 0x001F0000)
                Device (EC0)
                {
                    Name (_HID, EisaId ("PNP0C09"))
                    Name (_CRS, ResourceTemplate ()
                    {
                        IO (Decode16, 0x0062, 0x0062, 0x00, 0x01)
                        IO (Decode16, 0x0066, 0x0066, 0x00, 0x01)
                    })
                    Name (ECOK, Zero)
                    Method (_REG, 2, NotSerialized)
                    {
                        If ((Arg0 == 0x03))
                        {
                            ECOK = Arg1
                            HCMD = 0x42
                        }
                    }
                    OperationRegion (ERAM, EmbeddedControl, Zero, 0xFF)
                    Field (ERAM, ByteAcc, Lock, Preserve)
                    {
                        Offset (0x30),
                        B0RC,   16,
                        B0FC,   16,
                        B0ST,   8,
                        B0RT,   16,
                            ,   4,
                        ACIN,   1,
                        Offset (0x38),
                        HCMD,   8
                    }
                    Mutex (ECMX, 0x00)
                }
            }
        }

        Device (BAT0)
        {
            Name (_HID, EisaId ("PNP0C0A"))
            Name (PBST, Package (0x04) { Zero, 0xFFFFFFFF, 0xFFFFFFFF, 0x2EE0 })
            Method (_STA, 0, NotSerialized)
            {
                If (\_SB.PCI0.LPCB.EC0.ECOK)
                {
                    Return (0x1F)
                }
                Return (0x0F)
            }
            Method (_BIF, 0, Serialized)
            {
                Name (PBIF, Package (0x0D) { One, 0x1388, Zero, One, 0x2EE0, 0xFA, 0x64, 0x0A, 0x0A, "M", "1", "LION", "Haiku" })
                PBIF [0x02] = (\_SB.PCI0.LPCB.EC0.B0FC * 0x0A)
                Return (PBIF)
            }
            Method (_BST, 0, NotSerialized)
            {
                Acquire (\_SB.PCI0.LPCB.EC0.ECMX, 0xFFFF)
                Local0 = \_SB.PCI0.LPCB.EC0.B0ST
                Local1 = \_SB.PCI0.LPCB.EC0.B0RC
                Release (\_SB.PCI0.LPCB.EC0.ECMX)
                Local2 = Zero
                While ((Local2 < 0x03))
                {
                    Local2++
                }
                If ((Local0 & 0x02))
                {
                    PBST [Zero] = 0x02
                }
                Else
                {
                    PBST [Zero] = Local2 - 0x02
                }
                PBST [One] = \_SB.PCI0.LPCB.EC0.B0RT
                PBST [0x02] = (Local1 * 0x0A)
                Return (PBST)
            }
        }

        Device (ADP1)
        {
            Name (_HID, "ACPI0003")
            Method (_PSR, 0, NotSerialized)
            {
                Return (\_SB.PCI0.LPCB.EC0.ACIN)
            }
        }
    }
}
