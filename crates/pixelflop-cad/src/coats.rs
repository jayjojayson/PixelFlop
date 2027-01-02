//! Fertige Oberflächen: Metalle, Hölzer, Steine, Stoffe, Leder, Lacke, Glas und was am Bau üblich ist.

use crate::model::Look;
use crate::skin::{Grain, Skin};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sort {
    Metal,
    Wood,
    Stone,
    Cloth,
    Leather,
    Paint,
    Glass,
    House,
}
impl Sort {
    pub const ALL: [Sort; 8] = [Sort::Metal, Sort::Wood, Sort::Stone, Sort::Cloth, Sort::Leather, Sort::Paint, Sort::Glass, Sort::House];
    pub fn name(self, de: bool) -> &'static str {
        let (d, e) = match self {
            Sort::Metal => ("Metalle", "Metals"),
            Sort::Wood => ("Hölzer", "Woods"),
            Sort::Stone => ("Steine", "Stones"),
            Sort::Cloth => ("Stoffe", "Fabrics"),
            Sort::Leather => ("Leder", "Leather"),
            Sort::Paint => ("Lacke", "Lacquers"),
            Sort::Glass => ("Glas", "Glass"),
            Sort::House => ("Wand, Boden und Dach", "Walls, Floors and Roofs"),
        };
        if de { d } else { e }
    }
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Coat {
    pub sort: Sort,
    pub de: &'static str,
    pub en: &'static str,
    pub color: [u8; 3],
    pub gloss: f32,
    pub clear: f32,
    /// Muster mit der Größe einer Kachel in Millimetern.
    pub skin: Option<(Grain, f64)>,
}
impl Coat {
    pub fn name(&self, de: bool) -> &'static str {
        if de { self.de } else { self.en }
    }
    pub fn metal(&self) -> bool {
        self.sort == Sort::Metal
    }
    /// Nur das Aussehen; Gewicht und Festigkeit folgen weiter dem Werkstoff.
    pub fn put(&self, l: &mut Look) {
        l.color = Some(self.color);
        (l.gloss, l.metal, l.clear) = (Some(self.gloss), Some(self.metal()), Some(self.clear));
        l.skin = self.skin.map(|(grain, size)| Skin { grain, size });
    }
    pub fn on(&self, l: &Look) -> bool {
        let mut x = l.clone();
        self.put(&mut x);
        x == *l
    }
    pub fn find(name: &str) -> Option<&'static Coat> {
        COATS.iter().find(|c| c.en.eq_ignore_ascii_case(name) || c.de.eq_ignore_ascii_case(name))
    }
}
macro_rules! coats {
    ($($sort:ident $de:literal $en:literal $color:tt $gloss:literal $clear:literal $($grain:ident $size:literal)?;)*) => {
        pub const COATS: &[Coat] = &[$(Coat { sort: Sort::$sort, de: $de, en: $en, color: $color, gloss: $gloss, clear: $clear, skin: coats!(@ $($grain $size)?) }),*];
    };
    (@) => { None };
    (@ $g:ident $s:literal) => { Some((Grain::$g, $s)) };
}
coats! {
    Metal "Chrom" "Chrome" [226, 230, 236] 0.98 0.0;
    Metal "Edelstahl gebürstet" "Brushed stainless steel" [186, 190, 196] 0.68 0.0 Brushed 40.0;
    Metal "Aluminium matt" "Matte aluminium" [204, 207, 212] 0.42 0.0;
    Metal "Aluminium schwarz eloxiert" "Black anodized aluminium" [44, 46, 52] 0.5 0.0;
    Metal "Stahl gedreht" "Turned steel" [164, 170, 178] 0.76 0.0 Turned 30.0;
    Metal "Gusseisen" "Cast iron" [88, 90, 94] 0.24 0.0 Concrete 30.0;
    Metal "Messing poliert" "Polished brass" [228, 186, 88] 0.9 0.0;
    Metal "Kupfer" "Brushed copper" [218, 128, 88] 0.72 0.0 Brushed 40.0;
    Metal "Bronze" "Bronze" [150, 104, 62] 0.58 0.0;
    Metal "Gold" "Gold" [255, 204, 92] 0.95 0.0;
    Metal "Roségold" "Rose gold" [240, 176, 156] 0.92 0.0;
    Wood "Eiche" "Oak" [194, 152, 102] 0.24 0.0 Wood 60.0;
    Wood "Buche" "Beech" [218, 172, 130] 0.24 0.0 Wood 40.0;
    Wood "Kiefer" "Pine" [230, 194, 138] 0.2 0.0 Wood 80.0;
    Wood "Ahorn" "Maple" [236, 214, 178] 0.28 0.0 Wood 40.0;
    Wood "Nussbaum geölt" "Oiled walnut" [110, 74, 50] 0.38 0.0 Wood 55.0;
    Wood "Kirsche" "Cherry" [172, 94, 58] 0.34 0.0 Wood 50.0;
    Wood "Räuchereiche" "Smoked oak" [84, 62, 48] 0.22 0.0 Wood 60.0;
    Wood "Ebenholz lackiert" "Lacquered ebony" [46, 36, 32] 0.86 0.0 Wood 30.0;
    Stone "Marmor weiß" "White marble" [240, 238, 234] 0.82 0.0 Marble 300.0;
    Stone "Marmor grün" "Green marble" [70, 104, 84] 0.82 0.0 Marble 300.0;
    Stone "Marmor schwarz" "Black marble" [52, 52, 56] 0.86 0.0 Marble 300.0;
    Stone "Granit grau" "Gray granite" [168, 166, 164] 0.62 0.0 Granite 60.0;
    Stone "Granit rot" "Red granite" [176, 112, 96] 0.62 0.0 Granite 60.0;
    Stone "Sandstein" "Sandstone" [214, 186, 142] 0.08 0.0 Concrete 120.0;
    Stone "Schiefer" "Slate" [74, 80, 88] 0.2 0.0 Concrete 160.0;
    Cloth "Leinen" "Linen" [222, 210, 186] 0.03 0.0 Fabric 20.0;
    Cloth "Baumwolle blau" "Blue cotton" [72, 104, 158] 0.03 0.0 Fabric 14.0;
    Cloth "Jeansstoff" "Denim" [58, 78, 116] 0.03 0.0 Fabric 10.0;
    Cloth "Wollstoff grau" "Gray wool" [142, 142, 146] 0.01 0.0 Fabric 32.0;
    Cloth "Samt bordeaux" "Burgundy velvet" [120, 26, 48] 0.16 0.0;
    Cloth "Kohlefaser" "Carbon fiber weave" [72, 74, 80] 0.88 0.0 Carbon 16.0;
    Leather "Leder cognac" "Cognac leather" [162, 92, 48] 0.44 0.0 Leather 40.0;
    Leather "Leder dunkelbraun" "Dark brown leather" [84, 54, 40] 0.44 0.0 Leather 40.0;
    Leather "Leder schwarz" "Black leather" [44, 42, 44] 0.5 0.0 Leather 40.0;
    Leather "Leder creme" "Cream leather" [226, 210, 184] 0.4 0.0 Leather 40.0;
    Leather "Wildleder" "Suede" [176, 138, 100] 0.01 0.0 Concrete 24.0;
    Paint "Klavierlack schwarz" "Piano black" [16, 16, 19] 0.98 0.0;
    Paint "Hochglanz weiß" "Glossy white" [244, 244, 242] 0.94 0.0;
    Paint "Autolack rot" "Car paint red" [184, 22, 28] 0.95 0.0;
    Paint "Autolack blau" "Car paint blue" [24, 62, 148] 0.95 0.0;
    Paint "Seidenmatt salbei" "Satin sage" [150, 168, 144] 0.36 0.0;
    Paint "Pulverbeschichtung anthrazit" "Anthracite powder coat" [58, 62, 68] 0.24 0.0;
    Paint "Mattlack sand" "Matte sand" [212, 198, 176] 0.08 0.0;
    Glass "Klarglas" "Clear glass" [236, 246, 244] 0.97 0.86;
    Glass "Milchglas" "Frosted glass" [232, 240, 242] 0.3 0.5;
    Glass "Grünglas" "Green glass" [92, 172, 124] 0.95 0.66;
    Glass "Blauglas" "Blue glass" [84, 140, 214] 0.95 0.66;
    Glass "Rauchglas" "Smoked glass" [86, 84, 88] 0.95 0.56;
    Glass "Bernstein" "Amber" [232, 152, 44] 0.92 0.52;
    House "Klinker rot" "Red brick" [158, 78, 58] 0.1 0.0 Bricks 500.0;
    House "Klinker hell" "Light brick" [206, 182, 148] 0.1 0.0 Bricks 500.0;
    House "Putz weiß" "White plaster" [240, 237, 230] 0.02 0.0 Concrete 300.0;
    House "Sichtbeton" "Exposed concrete" [178, 178, 176] 0.14 0.0 Concrete 1200.0;
    House "Fliesen weiß" "White tiles" [240, 242, 242] 0.86 0.0 Tiles 400.0;
    House "Fliesen anthrazit" "Anthracite tiles" [82, 86, 92] 0.5 0.0 Tiles 1200.0;
    House "Dielen Eiche" "Oak floorboards" [196, 152, 102] 0.28 0.0 Planks 1200.0;
    House "Dielen hell" "Light floorboards" [226, 198, 156] 0.28 0.0 Planks 1200.0;
    House "Dachziegel rot" "Red roof tiles" [172, 84, 58] 0.14 0.0 Shingles 1200.0;
    House "Dachschiefer" "Roof slate" [78, 84, 94] 0.26 0.0 Shingles 1000.0;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_surface_is_named_once_and_finds_itself() {
        for (i, c) in COATS.iter().enumerate() {
            assert!(COATS[..i].iter().all(|d| d.de != c.de && d.en != c.en), "{}", c.de);
            assert_eq!(Coat::find(c.en), Some(c));
            let mut l = Look::default();
            assert!(!c.on(&l));
            c.put(&mut l);
            assert!(c.on(&l) && l.material == 0);
        }
        assert!(Sort::ALL.iter().all(|s| COATS.iter().filter(|c| c.sort == *s).count() >= 5));
    }
}
