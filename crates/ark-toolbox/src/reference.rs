use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReferenceEntry {
    pub category: &'static str,
    pub key: &'static str,
    pub title: &'static str,
    pub summary: &'static str,
}

const REFERENCE_TABLE: &[ReferenceEntry] = &[
    ReferenceEntry {
        category: "electronics",
        key: "ohm",
        title: "Ohm's & Power Laws",
        summary: "V = I * R | P = V * I = I^2 * R = V^2 / R",
    },
    ReferenceEntry {
        category: "radio",
        key: "dipole",
        title: "Half-Wave Dipole Antenna Length",
        summary: "L_total (meters) = 142.65 / f_MHz (each leg = 71.32 / f_MHz)",
    },
    ReferenceEntry {
        category: "radio",
        key: "emergency-freq",
        title: "International Emergency & Distress Frequencies",
        summary: "VHF Marine Ch16: 156.800 MHz | Aviation Guard: 121.500 MHz | 2m Amateur Simplex: 146.520 / 145.500 MHz | PMR446 Ch1: 446.00625 MHz",
    },
    ReferenceEntry {
        category: "chemistry",
        key: "water-chlorination",
        title: "Emergency Water Disinfection (Unscented Sodium Hypochlorite 5-6%)",
        summary: "Clear water: 2 drops (0.1 mL) per 1 L, wait 30 min. Cloudy water: filter first, 4 drops per 1 L, wait 60 min.",
    },
    ReferenceEntry {
        category: "morse",
        key: "sos",
        title: "International Morse Code Essentials",
        summary: "SOS: ... --- ... | A .- | B -... | C -.-. | D -.. | E . | F ..-. | G --. | H .... | I .. | K -.- | M -- | N -. | O --- | R .-. | S ... | T -",
    },
    ReferenceEntry {
        category: "computing",
        key: "subnet-private",
        title: "RFC 1918 Private IPv4 Ranges",
        summary: "10.0.0.0/8 (10.0.0.0–10.255.255.255) | 172.16.0.0/12 (172.16–172.31) | 192.168.0.0/16",
    },
];

pub fn search_quick_reference(query: &str) -> Vec<ReferenceEntry> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return REFERENCE_TABLE.to_vec();
    }
    REFERENCE_TABLE
        .iter()
        .filter(|e| {
            e.category.to_ascii_lowercase().contains(&q)
                || e.key.to_ascii_lowercase().contains(&q)
                || e.title.to_ascii_lowercase().contains(&q)
                || e.summary.to_ascii_lowercase().contains(&q)
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::{
        CyberOperation, convert_physical_unit, evaluate_scientific, execute_cyber_operation,
        search_quick_reference,
    };

    #[test]
    fn scientific_calculator_units_cyber_and_reference_work_offline() {
        let eval =
            evaluate_scientific("142.65 / 146.52 + sqrt(16) + 0x10").expect("evaluate expression");
        assert!((eval.value - 20.973587).abs() < 1e-4);

        let int_eval = evaluate_scientific("2^10").expect("2^10");
        assert_eq!(int_eval.hex_int.as_deref(), Some("0x400"));

        let temp = convert_physical_unit(100.0, "C", "F").expect("100C -> 212F");
        assert!((temp.output_value - 212.0).abs() < 1e-6);

        let dist = convert_physical_unit(1.0, "nmi", "m").expect("1 nmi -> 1852 m");
        assert!((dist.output_value - 1852.0).abs() < 1e-6);

        let b64 = execute_cyber_operation(&CyberOperation::Base64Encode, "ARK Vault")
            .expect("base64 enc");
        let dec = execute_cyber_operation(&CyberOperation::Base64Decode, &b64.result_text)
            .expect("base64 dec");
        assert_eq!(dec.result_text, "ARK Vault");

        let rx = execute_cyber_operation(
            &CyberOperation::RadixConvert {
                from_base: 16,
                to_base: 2,
            },
            "FF",
        )
        .expect("radix");
        assert_eq!(rx.result_text, "11111111");

        assert!(!search_quick_reference("dipole").is_empty());
    }
}
