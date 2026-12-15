//! Los modos de la ventana: qué puede hacer este binario hoy, y qué no.
//!
//! Un modo no es un tema ni una preferencia: es la verdad del binario, y la ventana la dice antes
//! de ofrecer nada. Son los mismos dos modos que tiene el servidor MCP (`campus-cli::acceso`) más
//! el de la ventana con motor externo:
//!
//! | `Modo` | Qué hay detrás | Qué se puede ofrecer |
//! | --- | --- | --- |
//! | [`Modo::Cerrado`] | nada: ni sesión, ni datos, ni red | nada que necesite una sesión; se dice por qué |
//! | [`Modo::Fixtures`] | el Campus sintético compilado en el binario | las órdenes que el motor sintético sabe hacer, con aviso de demostración |
//! | [`Modo::Motor`] | un programa aparte por el contrato de líneas JSON de #40 | lo que ese programa ofrezca, resuelto por él |
//!
//! **El de por defecto es el cerrado**, igual que en el servidor: un binario que no tiene sesión no
//! puede enseñar datos como si los tuviera. La diferencia con el servidor es que aquí, en modo
//! cerrado, la ventana sigue teniendo algo que decir —que no hay motor de acceso, dónde va la
//! credencial y cómo se borra— y eso sí se ofrece, porque no necesita sesión.

/// De dónde salen los estados y qué se puede ofrecer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Modo {
    /// Sin motor de acceso: ni sesión, ni datos, ni red. Es el modo por defecto.
    #[default]
    Cerrado,
    /// El Campus sintético de las fixtures. Es una demostración y se dice en la ventana.
    Fixtures,
    /// Un programa aparte que implementa el contrato de líneas JSON de #40.
    Motor,
}

impl Modo {
    /// La clave del argumento (`--modo`), en minúsculas.
    #[must_use]
    pub fn clave(self) -> &'static str {
        match self {
            Self::Cerrado => "cerrado",
            Self::Fixtures => "fixtures",
            Self::Motor => "motor",
        }
    }

    /// El modo que corresponde a una clave. Lo que no se conoce no se adivina.
    #[must_use]
    pub fn desde_clave(clave: &str) -> Option<Self> {
        Some(match clave.trim() {
            "cerrado" => Self::Cerrado,
            "fixtures" | "demostracion" | "demostración" => Self::Fixtures,
            "motor" => Self::Motor,
            _ => return None,
        })
    }

    /// La etiqueta corta que se pinta en la cabecera de la ventana.
    #[must_use]
    pub fn etiqueta(self) -> &'static str {
        match self {
            Self::Cerrado => "Modo cerrado: sin sesión, sin datos y sin red",
            Self::Fixtures => "Modo de demostración: los datos son inventados",
            Self::Motor => "Modo de acceso: el motor lo lleva un programa aparte",
        }
    }

    /// La frase que explica el modo. Se pinta siempre, en las dos pantallas.
    #[must_use]
    pub fn detalle(self) -> &'static str {
        match self {
            Self::Cerrado => {
                "Este binario no trae motor de acceso: no hay ninguna sesión guardada, ni datos del \
                 Campus, ni una sola petición de red. Todo lo que necesitaría una sesión está \
                 apagado y se dice, en vez de ofrecerse."
            }
            Self::Fixtures => {
                "Demostración: los datos son inventados, no hay ninguna sesión detrás y ninguna \
                 escritura llega a ningún sitio. Es el Campus sintético de las fixtures, el mismo \
                 que sirve CAMPUS_USC_RS_FIXTURES en el servidor, y va separado del modo real."
            }
            Self::Motor => {
                "El acceso lo lleva un programa aparte por el contrato de líneas JSON de #40: esta \
                 ventana solo pide la orden y pinta lo que contesta. Ese programa es el que entra y \
                 el que guarda la sesión, no esta ventana."
            }
        }
    }

    /// Si lo que se ve es una demostración y hay que decirlo.
    #[must_use]
    pub fn es_demostracion(self) -> bool {
        matches!(self, Self::Fixtures)
    }

    /// Si el modo tiene algo detrás que pueda dar una sesión. En cerrado, no.
    #[must_use]
    pub fn admite_sesion(self) -> bool {
        !matches!(self, Self::Cerrado)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_modo_por_defecto_es_el_cerrado() {
        assert_eq!(Modo::default(), Modo::Cerrado);
        assert!(!Modo::Cerrado.admite_sesion());
        assert!(Modo::Fixtures.admite_sesion());
        assert!(Modo::Motor.admite_sesion());
    }

    #[test]
    fn las_claves_del_argumento_van_y_vuelven() {
        for modo in [Modo::Cerrado, Modo::Fixtures, Modo::Motor] {
            assert_eq!(Modo::desde_clave(modo.clave()), Some(modo));
        }
        assert_eq!(Modo::desde_clave(" demostracion "), Some(Modo::Fixtures));
        assert_eq!(Modo::desde_clave("Produccion"), None);
        assert_eq!(Modo::desde_clave(""), None);
    }

    #[test]
    fn cada_modo_tiene_etiqueta_y_explicacion_propias() {
        let etiquetas: Vec<&str> = [Modo::Cerrado, Modo::Fixtures, Modo::Motor]
            .iter()
            .map(|modo| modo.etiqueta())
            .collect();
        let detalles: Vec<&str> = [Modo::Cerrado, Modo::Fixtures, Modo::Motor]
            .iter()
            .map(|modo| modo.detalle())
            .collect();
        for (indice, etiqueta) in etiquetas.iter().enumerate() {
            assert_ne!(etiqueta.trim(), "");
            assert!(
                !etiquetas
                    .iter()
                    .skip(indice + 1)
                    .any(|otra| otra == etiqueta),
                "dos modos con la misma etiqueta"
            );
        }
        for (indice, detalle) in detalles.iter().enumerate() {
            assert_ne!(detalle.trim(), "");
            assert!(
                !detalles.iter().skip(indice + 1).any(|otro| otro == detalle),
                "dos modos con la misma explicación"
            );
        }
    }

    #[test]
    fn solo_las_fixtures_son_una_demostracion_y_lo_dicen() {
        assert!(Modo::Fixtures.es_demostracion());
        assert!(!Modo::Cerrado.es_demostracion());
        assert!(!Modo::Motor.es_demostracion());
        assert!(
            Modo::Fixtures.detalle().contains("inventados"),
            "la demostración tiene que decirlo en la propia ventana"
        );
    }

    #[test]
    fn el_modo_cerrado_dice_que_no_hay_motor_y_que_no_hay_red() {
        let detalle = Modo::Cerrado.detalle();
        assert!(detalle.contains("no trae motor de acceso"), "{detalle}");
        assert!(detalle.contains("red"), "{detalle}");
    }
}
