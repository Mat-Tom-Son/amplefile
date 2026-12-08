use super::model::Palette;
#[derive(Clone, Copy)]
pub struct Ground {
    pub canvas: u32,
    pub surface: u32,
    pub subtle: u32,
    pub hover: u32,
    pub border: u32,
    pub strong: u32,
    pub text: u32,
    pub muted: u32,
}
impl Palette {
    pub fn swatch(self, light: bool) -> (u32, u32, u32) {
        if self == Self::Original {
            let tokens = if light {
                super::theme::LIGHT
            } else {
                super::theme::DARK
            };
            let canvas = if light { tokens.sidebar } else { tokens.panel };
            return (canvas, tokens.card, tokens.text);
        }
        let ground = self.ground(light);
        (ground.canvas, ground.surface, ground.text)
    }

    pub fn ground(self, light: bool) -> Ground {
        match (self, light) {
            (Self::Original, true) => Ground {
                canvas: 0xe9eae6,
                surface: 0xfafbf8,
                subtle: 0xf0f1ed,
                hover: 0xdce2d8,
                border: 0xdce0d7,
                strong: 0xc3cabe,
                text: 0x29322f,
                muted: 0x5c6460,
            },
            (Self::Original, false) => Ground {
                canvas: 0x202425,
                surface: 0x242a2c,
                subtle: 0x292f31,
                hover: 0x414b4d,
                border: 0x394143,
                strong: 0x4a5455,
                text: 0xe6eae7,
                muted: 0xb3bcb7,
            },
            (Self::Paper, true) => Ground {
                canvas: 0xeeeae2,
                surface: 0xfaf7f0,
                subtle: 0xf0ebe0,
                hover: 0xe7e0d3,
                border: 0xdcd4c6,
                strong: 0xb9af9c,
                text: 0x302d27,
                muted: 0x696154,
            },
            (Self::Paper, false) => Ground {
                canvas: 0x1c1a17,
                surface: 0x24211d,
                subtle: 0x2c2822,
                hover: 0x383229,
                border: 0x494238,
                strong: 0x726857,
                text: 0xf1eade,
                muted: 0xbcb19f,
            },
            (Self::Neutral, true) => Ground {
                canvas: 0xefefef,
                surface: 0xfafafa,
                subtle: 0xededed,
                hover: 0xe3e3e3,
                border: 0xd8d8d8,
                strong: 0xb7b7b7,
                text: 0x252525,
                muted: 0x616161,
            },
            (Self::Neutral, false) => Ground {
                canvas: 0x171717,
                surface: 0x202020,
                subtle: 0x292929,
                hover: 0x343434,
                border: 0x404040,
                strong: 0x686868,
                text: 0xeeeeee,
                muted: 0xb4b4b4,
            },
            (Self::Slate, true) => Ground {
                canvas: 0xe9eef2,
                surface: 0xf6f9fb,
                subtle: 0xe7edf1,
                hover: 0xdbe4eb,
                border: 0xcdd8e0,
                strong: 0x9badbc,
                text: 0x243541,
                muted: 0x516674,
            },
            (Self::Slate, false) => Ground {
                canvas: 0x121b21,
                surface: 0x1a272f,
                subtle: 0x22343e,
                hover: 0x2b424e,
                border: 0x354c5a,
                strong: 0x577582,
                text: 0xe5eff4,
                muted: 0xa5bcc9,
            },
            (Self::Ink, true) => Ground {
                canvas: 0xe9e9eb,
                surface: 0xffffff,
                subtle: 0xededf0,
                hover: 0xe0e0e5,
                border: 0xceced5,
                strong: 0x9e9eaa,
                text: 0x18181c,
                muted: 0x575762,
            },
            (Self::Ink, false) => Ground {
                canvas: 0x050507,
                surface: 0x0e0e11,
                subtle: 0x19191e,
                hover: 0x25252d,
                border: 0x35353f,
                strong: 0x626273,
                text: 0xf4f4f6,
                muted: 0xb3b3c2,
            },
        }
    }
}
