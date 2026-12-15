//! Temas y contraste medido, no estimado.
//!
//! Los colores viven aquí y no en la cáscara por una razón práctica: el contraste se puede
//! calcular sin pintar nada, así que se prueba como una propiedad y no como una impresión. La
//! fórmula es la de WCAG 2.1 (luminancia relativa con la corrección de sRGB y la razón
//! `(L1 + 0,05) / (L2 + 0,05)`), y los umbrales que se exigen son los de AA: 4,5:1 para texto y
//! 3:1 para componentes y bordes. El tema de alto contraste sube el texto a 7:1 (AAA).
//!
//! Lo que esto **no** demuestra: que el color se vea bien en una pantalla concreta, con brillo
//! bajo o a pleno sol. Eso no lo dice una fórmula, y está en los límites del documento.

/// Un color con sus tres componentes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    /// Rojo.
    pub r: u8,
    /// Verde.
    pub g: u8,
    /// Azul.
    pub b: u8,
}

impl Color {
    /// Un color a partir de sus componentes.
    #[must_use]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// Luminancia relativa de WCAG 2.1.
    #[must_use]
    pub fn luminancia(self) -> f64 {
        0.2126 * canal_lineal(self.r)
            + 0.7152 * canal_lineal(self.g)
            + 0.0722 * canal_lineal(self.b)
    }

    /// La razón de contraste entre dos colores, entre 1 y 21.
    #[must_use]
    pub fn contraste(self, otro: Self) -> f64 {
        let claro = self.luminancia().max(otro.luminancia());
        let oscuro = self.luminancia().min(otro.luminancia());
        (claro + 0.05) / (oscuro + 0.05)
    }
}

fn canal_lineal(canal: u8) -> f64 {
    let canal = f64::from(canal) / 255.0;
    if canal <= 0.040_45 {
        canal / 12.92
    } else {
        ((canal + 0.055) / 1.055).powf(2.4)
    }
}

/// Qué tema está puesto.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tema {
    /// Claro.
    #[default]
    Claro,
    /// Oscuro.
    Oscuro,
    /// Alto contraste: para quien no distingue matices o mira una pantalla con reflejos.
    AltoContraste,
}

impl Tema {
    /// El siguiente tema del ciclo claro → oscuro → alto contraste → claro.
    #[must_use]
    pub fn siguiente(self) -> Self {
        match self {
            Self::Claro => Self::Oscuro,
            Self::Oscuro => Self::AltoContraste,
            Self::AltoContraste => Self::Claro,
        }
    }

    /// El texto del botón que cambia de tema: dice a dónde va, no dónde está.
    #[must_use]
    pub fn etiqueta(self) -> &'static str {
        match self {
            Self::Claro => "Tema: claro",
            Self::Oscuro => "Tema: oscuro",
            Self::AltoContraste => "Tema: alto contraste",
        }
    }

    /// El nombre accesible del botón de tema, que explica qué va a pasar.
    #[must_use]
    pub fn nombre_accesible(self) -> String {
        format!(
            "{} (pulsa para cambiar a {})",
            self.etiqueta(),
            self.siguiente().etiqueta()
        )
    }
}

/// Para qué se usa un color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rol {
    /// El fondo de la ventana.
    Fondo,
    /// El fondo de un bloque o una fila.
    Superficie,
    /// El texto normal.
    Texto,
    /// El texto secundario (detalles).
    TextoSuave,
    /// El fondo de la acción principal.
    Primario,
    /// El texto encima del primario.
    SobrePrimario,
    /// Un borde.
    Borde,
    /// El anillo de foco.
    Foco,
    /// Texto de un estado correcto.
    Bien,
    /// Texto de aviso.
    Aviso,
    /// Texto de fallo.
    Fallo,
    /// Texto neutro (sin conexión, opcional).
    Neutro,
}

/// Los doce colores de un tema. Se guardan como campos y no como un `match` por rol para que
/// dos roles con el mismo color se lean como lo que son: la misma decisión.
#[derive(Debug, Clone, Copy)]
struct Colores {
    fondo: Color,
    superficie: Color,
    texto: Color,
    texto_suave: Color,
    primario: Color,
    sobre_primario: Color,
    borde: Color,
    foco: Color,
    bien: Color,
    aviso: Color,
    fallo: Color,
    neutro: Color,
}

const CLARO: Colores = Colores {
    fondo: Color::rgb(0xFF, 0xFF, 0xFF),
    superficie: Color::rgb(0xF2, 0xF4, 0xF8),
    texto: Color::rgb(0x1A, 0x1D, 0x24),
    texto_suave: Color::rgb(0x4C, 0x51, 0x60),
    primario: Color::rgb(0x0B, 0x4C, 0x94),
    sobre_primario: Color::rgb(0xFF, 0xFF, 0xFF),
    borde: Color::rgb(0x76, 0x7C, 0x8C),
    foco: Color::rgb(0x0B, 0x4C, 0x94),
    bien: Color::rgb(0x1A, 0x62, 0x35),
    aviso: Color::rgb(0x7A, 0x4E, 0x00),
    fallo: Color::rgb(0x99, 0x1B, 0x1B),
    neutro: Color::rgb(0x4C, 0x51, 0x60),
};

const OSCURO: Colores = Colores {
    fondo: Color::rgb(0x12, 0x14, 0x1A),
    superficie: Color::rgb(0x1E, 0x22, 0x2B),
    texto: Color::rgb(0xEC, 0xEE, 0xF3),
    texto_suave: Color::rgb(0xB6, 0xBC, 0xCA),
    primario: Color::rgb(0x8F, 0xBC, 0xFF),
    sobre_primario: Color::rgb(0x08, 0x0E, 0x1C),
    borde: Color::rgb(0x7A, 0x82, 0x94),
    foco: Color::rgb(0xA8, 0xCB, 0xFF),
    bien: Color::rgb(0x86, 0xD6, 0xA5),
    aviso: Color::rgb(0xF2, 0xC9, 0x77),
    fallo: Color::rgb(0xFF, 0x9E, 0x9E),
    neutro: Color::rgb(0xB6, 0xBC, 0xCA),
};

const ALTO_CONTRASTE: Colores = Colores {
    fondo: Color::rgb(0x00, 0x00, 0x00),
    superficie: Color::rgb(0x0A, 0x0A, 0x0A),
    texto: Color::rgb(0xFF, 0xFF, 0xFF),
    texto_suave: Color::rgb(0xE8, 0xE8, 0xE8),
    primario: Color::rgb(0xFF, 0xD4, 0x00),
    sobre_primario: Color::rgb(0x00, 0x00, 0x00),
    borde: Color::rgb(0xFF, 0xFF, 0xFF),
    foco: Color::rgb(0xFF, 0xFF, 0x00),
    bien: Color::rgb(0x6F, 0xFF, 0xA0),
    aviso: Color::rgb(0xFF, 0xD4, 0x00),
    fallo: Color::rgb(0xFF, 0x8A, 0x80),
    neutro: Color::rgb(0xE8, 0xE8, 0xE8),
};

/// La paleta de un tema.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Paleta {
    tema: Tema,
}

impl Default for Paleta {
    fn default() -> Self {
        Self::de(Tema::Claro)
    }
}

impl Paleta {
    /// La paleta de un tema.
    #[must_use]
    pub fn de(tema: Tema) -> Self {
        Self { tema }
    }

    /// De qué tema es.
    #[must_use]
    pub fn tema(&self) -> Tema {
        self.tema
    }

    /// El color de un rol.
    #[must_use]
    pub fn color(&self, rol: Rol) -> Color {
        let colores = match self.tema {
            Tema::Claro => CLARO,
            Tema::Oscuro => OSCURO,
            Tema::AltoContraste => ALTO_CONTRASTE,
        };
        match rol {
            Rol::Fondo => colores.fondo,
            Rol::Superficie => colores.superficie,
            Rol::Texto => colores.texto,
            Rol::TextoSuave => colores.texto_suave,
            Rol::Primario => colores.primario,
            Rol::SobrePrimario => colores.sobre_primario,
            Rol::Borde => colores.borde,
            Rol::Foco => colores.foco,
            Rol::Bien => colores.bien,
            Rol::Aviso => colores.aviso,
            Rol::Fallo => colores.fallo,
            Rol::Neutro => colores.neutro,
        }
    }

    /// El contraste de un rol contra el fondo.
    #[must_use]
    pub fn contraste_con_fondo(&self, rol: Rol) -> f64 {
        self.color(rol).contraste(self.color(Rol::Fondo))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEMAS: [Tema; 3] = [Tema::Claro, Tema::Oscuro, Tema::AltoContraste];

    fn texto_roles() -> [Rol; 6] {
        [
            Rol::Texto,
            Rol::TextoSuave,
            Rol::Bien,
            Rol::Aviso,
            Rol::Fallo,
            Rol::Neutro,
        ]
    }

    #[test]
    fn el_texto_llega_al_menos_a_aa_en_los_tres_temas() {
        for tema in TEMAS {
            let paleta = Paleta::de(tema);
            for rol in texto_roles() {
                let razon = paleta.contraste_con_fondo(rol);
                assert!(
                    razon >= 4.5,
                    "{tema:?} {rol:?} tiene {razon:.2}:1 y necesita 4,5:1"
                );
            }
        }
    }

    #[test]
    fn el_alto_contraste_llega_a_aaa_en_el_texto_principal() {
        let paleta = Paleta::de(Tema::AltoContraste);
        for rol in [Rol::Texto, Rol::TextoSuave] {
            let razon = paleta.contraste_con_fondo(rol);
            assert!(razon >= 7.0, "{rol:?} tiene {razon:.2}:1 y necesita 7:1");
        }
    }

    #[test]
    fn los_bordes_y_el_foco_se_ven_al_menos_a_3_a_1() {
        for tema in TEMAS {
            let paleta = Paleta::de(tema);
            for rol in [Rol::Borde, Rol::Foco] {
                let razon = paleta.contraste_con_fondo(rol);
                assert!(
                    razon >= 3.0,
                    "{tema:?} {rol:?} tiene {razon:.2}:1 y necesita 3:1"
                );
            }
        }
    }

    #[test]
    fn el_boton_principal_tiene_texto_legible_encima() {
        for tema in TEMAS {
            let paleta = Paleta::de(tema);
            let razon = paleta
                .color(Rol::Primario)
                .contraste(paleta.color(Rol::SobrePrimario));
            assert!(razon >= 4.5, "{tema:?} primario tiene {razon:.2}:1");
        }
    }

    #[test]
    fn la_superficie_se_distingue_del_fondo_sin_ser_otro_texto() {
        for tema in TEMAS {
            let paleta = Paleta::de(tema);
            let razon = paleta
                .color(Rol::Superficie)
                .contraste(paleta.color(Rol::Fondo));
            assert!(
                razon > 1.0,
                "{tema:?} superficie y fondo son el mismo color"
            );
            assert!(razon < 4.5, "{tema:?} la superficie compite con el texto");
        }
    }

    #[test]
    fn los_tres_temas_son_distintos_y_el_ciclo_cierra() {
        let mut tema = Tema::Claro;
        let mut vistos = Vec::new();
        for _ in 0..3 {
            vistos.push(tema);
            tema = tema.siguiente();
        }
        assert_eq!(tema, Tema::Claro);
        assert_eq!(vistos, vec![Tema::Claro, Tema::Oscuro, Tema::AltoContraste]);
        assert_ne!(
            Paleta::de(Tema::Claro).color(Rol::Fondo),
            Paleta::de(Tema::Oscuro).color(Rol::Fondo)
        );
    }

    #[test]
    fn el_contraste_es_simetrico_y_va_de_1_a_21() {
        let blanco = Color::rgb(255, 255, 255);
        let negro = Color::rgb(0, 0, 0);
        assert!((blanco.contraste(negro) - 21.0).abs() < 0.01);
        assert!((blanco.contraste(blanco) - 1.0).abs() < 0.001);
        assert!((blanco.contraste(negro) - negro.contraste(blanco)).abs() < f64::EPSILON);
    }

    #[test]
    fn el_boton_de_tema_dice_a_donde_va() {
        assert_eq!(Tema::Claro.etiqueta(), "Tema: claro");
        assert!(Tema::Claro.nombre_accesible().contains("oscuro"));
        assert!(Tema::AltoContraste.nombre_accesible().contains("claro"));
    }
}
