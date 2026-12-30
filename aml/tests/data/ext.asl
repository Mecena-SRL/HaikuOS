// Porte rivolte all'esterno (ExternalFacingPort) come le descrivono i portatili. Compilato con `iasl ext.asl`.
DefinitionBlock ("", "DSDT", 2, "HAIKU", "EXT", 1)
{
    Scope (\_SB)
    {
        Device (PC00)
        {
            Name (_HID, EisaId ("PNP0A08"))
            Name (_CID, EisaId ("PNP0A03"))
            Device (TRP0)   // presa Thunderbolt: descrizione da un nome
            {
                Name (_ADR, 0x00070000)
                Name (_DSD, Package () {
                    ToUUID ("6211e2c0-58a3-4af3-90e1-927a4e0c55a4"), Package () { Package () { "HotPlugSupportInD3", 1 } },
                    ToUUID ("efcc06cc-73ac-4bc3-bff0-76143807c389"), Package () { Package () { "ExternalFacingPort", 1 }, Package () { "UID", 0 } }
                })
            }
            Device (TRP1)   // da un metodo, e spenta nel BIOS
            {
                Name (_ADR, 0x00070001)
                Method (_DSD, 0) { Return (Package () {
                    ToUUID ("efcc06cc-73ac-4bc3-bff0-76143807c389"), Package () { Package () { "ExternalFacingPort", Zero } } }) }
            }
            Device (RP05)   // la porta sta dietro un ponte
            {
                Name (_ADR, 0x001C0004)
                Device (PXSX)
                {
                    Name (_ADR, Zero)
                    Method (_DSD, 0) { Return (Package () {
                        ToUUID ("efcc06cc-73ac-4bc3-bff0-76143807c389"), Package () { Package () { "ExternalFacingPort", One } } }) }
                }
            }
            Device (RP09)   // lo stesso nome sotto un altro identificativo non vale
            {
                Name (_ADR, 0x001D0000)
                Name (_DSD, Package () {
                    ToUUID ("6211e2c0-58a3-4af3-90e1-927a4e0c55a4"), Package () { Package () { "ExternalFacingPort", 1 } } })
            }
        }
        Device (PC80)   // un altro bus di partenza
        {
            Name (_HID, EisaId ("PNP0A08"))
            Name (_BBN, 0x80)
            Device (RP01)
            {
                Name (_ADR, 0x00010000)
                Name (_DSD, Package () {
                    ToUUID ("efcc06cc-73ac-4bc3-bff0-76143807c389"), Package () { Package () { "ExternalFacingPort", 1 } } })
            }
        }
    }
}
