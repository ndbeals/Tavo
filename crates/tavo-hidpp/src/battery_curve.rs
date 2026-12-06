//! G HUB's battery discharge curve, used to turn millivolts into a percentage.

/// (volts, mWh used so far) rows, highest voltage first.
#[derive(Debug, Clone, PartialEq)]
pub struct Curve(pub Vec<(f32, f32)>);

impl Curve {
    /// Rows of the `<discharge>` CDATA block: `index,volts,mWh` per line.
    pub fn parse_ghub_xml(xml: &str) -> Option<Curve> {
        let s = &xml[xml.find("<discharge")?..];
        let s = &s[s.find("<![CDATA[")? + 9..];
        let s = &s[..s.find("]]>")?];
        let rows: Vec<(f32, f32)> = s
            .lines()
            .filter_map(|l| {
                let mut f = l.trim().split(',').skip(1).map(|x| x.parse::<f32>());
                Some((f.next()?.ok()?, f.next()?.ok()?))
            })
            .collect();
        (!rows.is_empty()).then_some(Curve(rows))
    }

    /// Remaining charge: share of the curve's total energy not yet used at this voltage.
    pub fn percent(&self, mv: u16) -> u8 {
        let v = mv as f32 / 1000.0;
        let Some(total) = self.0.last().map(|r| r.1) else {
            return 0;
        };
        let used = self
            .0
            .iter()
            .find(|(cv, _)| *cv <= v)
            .map_or(total, |r| r.1);
        (100.0 * (1.0 - used / total)).round() as u8
    }
}

/// `C:\ProgramData\LGHUB\depots\*\{model_dir}\battery.xml`.
/// G HUB's installed copy, if G HUB is installed. Without it the daemon uses the curve it learns
/// from its own battery log, and until then the window shows the voltage: no Logitech curve is
/// shipped (decided 2026-12-06).
pub fn find_ghub_curve(model_dir: &str) -> Option<Curve> {
    std::fs::read_dir(r"C:\ProgramData\LGHUB\depots")
        .ok()?
        .flatten()
        .find_map(|e| std::fs::read_to_string(e.path().join(model_dir).join("battery.xml")).ok())
        .and_then(|xml| Curve::parse_ghub_xml(&xml))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_from_curve() {
        let c = Curve(vec![(4.186, 1.0), (4.0, 50.0), (3.8, 90.0), (3.5, 100.0)]);
        assert_eq!(c.percent(4200), 99);
        assert_eq!(c.percent(4000), 50);
        assert_eq!(c.percent(3900), 10); // first row at or below 3.9 V is 3.8 V
        assert_eq!(c.percent(3000), 0);
    }

    #[test]
    fn parses_inline_xml() {
        let xml = "<battery><charge><![CDATA[\n0,4.5,1\n]]></charge>\n<discharge><![CDATA[\n0,4.1,2.0\n1,3.9,60.0\nbad line\n2,3.6,100.0\n]]></discharge></battery>";
        assert_eq!(
            Curve::parse_ghub_xml(xml),
            Some(Curve(vec![(4.1, 2.0), (3.9, 60.0), (3.6, 100.0)]))
        );
        assert_eq!(Curve::parse_ghub_xml("<battery/>"), None);
        // markers missing or out of order: None, not a panic
        assert_eq!(
            Curve::parse_ghub_xml("<discharge>]]><![CDATA[\n0,4.1,2.0\n"),
            None
        );
        assert_eq!(Curve::parse_ghub_xml("<discharge>0,4.1,2.0]]>"), None);
    }
}
