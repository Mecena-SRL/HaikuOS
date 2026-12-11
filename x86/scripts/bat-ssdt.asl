// Batteria finta per test-battery.sh: carica dalla CMOS di QEMU (0x15-0x16 = 640 KB di memoria
// base) con un IndexField sulle porte 0x70/0x71. 640 * 5 su 6400 = 50%, in scarica; alimentatore staccato.
DefinitionBlock ("", "SSDT", 2, "HAIKU", "BATQEMU", 1)
{
    Scope (\_SB)
    {
        OperationRegion (CMS, SystemIO, 0x70, 0x02)
        Field (CMS, ByteAcc, NoLock, Preserve)
        {
            CIDX, 8,
            CDAT, 8
        }
        IndexField (CIDX, CDAT, ByteAcc, NoLock, Preserve)
        {
            Offset (0x15),
            BMEM, 16
        }
        Device (BAT0)
        {
            Name (_HID, EisaId ("PNP0C0A"))
            Name (_UID, One)
            Method (_STA, 0, NotSerialized)
            {
                Return (0x1F)
            }
            Method (_BIF, 0, NotSerialized)
            {
                Return (Package (0x0D) { One, 0x1900, 0x1900, One, 0x2EE0, 0xFA, 0x64, 0x0A, 0x0A, "QEMU", "1", "LION", "Haiku" })
            }
            Name (PBST, Package (0x04) { One, 0x03E8, Zero, 0x2EE0 })
            Method (_BST, 0, NotSerialized)
            {
                PBST [0x02] = (BMEM * 0x05)
                Return (PBST)
            }
        }
        Device (ADP1)
        {
            Name (_HID, "ACPI0003")
            Method (_PSR, 0, NotSerialized)
            {
                Return (Zero)
            }
        }
    }
}
