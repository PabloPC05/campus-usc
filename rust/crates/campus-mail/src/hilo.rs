//! El hilo: agrupar por la raíz de `References`, con un `id` que no cambia entre motores.
//!
//! La regla viene de la auditoría de `#39` y es corta, pero con trampa: **el primer** `References`
//! es la raíz; si no hay, el `Message-ID` propio; y el hilo es `cuenta:sha1(raíz)[:10]`. Un mensaje
//! sin ninguna de las dos cosas no se inventa: se queda sin `hilo`, porque un identificador
//! aleatorio haría que el mismo mensaje apareciera en dos hilos distintos en dos ejecuciones.

use std::collections::BTreeMap;

use crate::huella::huella_corta;

/// Las claves de un mensaje que deciden su hilo.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Claves {
    /// El `Message-ID` del propio mensaje, sin los ángulos.
    pub message_id: Option<String>,
    /// La cabecera `References` ya troceada, en orden.
    pub referencias: Vec<String>,
}

impl Claves {
    /// Las claves de un mensaje, a partir de las cabeceras tal como llegan.
    ///
    /// `references` es el valor de la cabecera con sus ángulos y sus espacios; `message_id` es el
    /// de `Message-ID`. Cualquiera de los dos puede faltar.
    #[must_use]
    pub fn desde_cabeceras(references: Option<&str>, message_id: Option<&str>) -> Self {
        Self {
            message_id: message_id.and_then(limpiar_identificador),
            referencias: trocear(references.unwrap_or_default()),
        }
    }

    /// La raíz del hilo: el primer `References`, o el propio `Message-ID`.
    #[must_use]
    pub fn raiz(&self) -> Option<&str> {
        self.referencias
            .first()
            .map(String::as_str)
            .or(self.message_id.as_deref())
    }
}

/// El identificador de hilo que ve el cliente: `cuenta:huella`.
#[must_use]
pub fn identificador(cuenta: &str, raiz: &str) -> String {
    format!("{cuenta}:{}", huella_corta(raiz.as_bytes()))
}

/// El hilo de un mensaje, si sus cabeceras lo permiten.
#[must_use]
pub fn de_mensaje(cuenta: &str, claves: &Claves) -> Option<String> {
    claves.raiz().map(|raiz| identificador(cuenta, raiz))
}

/// Agrupa mensajes por hilo. Los que no tienen raíz quedan fuera a propósito.
#[must_use]
pub fn agrupar(cuenta: &str, claves: &[Claves]) -> BTreeMap<String, Vec<usize>> {
    let mut grupos: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (indice, claves) in claves.iter().enumerate() {
        if let Some(hilo) = de_mensaje(cuenta, claves) {
            grupos.entry(hilo).or_default().push(indice);
        }
    }
    grupos
}

fn trocear(references: &str) -> Vec<String> {
    let mut salida = Vec::new();
    let mut resto = references;
    while let Some(inicio) = resto.find('<') {
        let Some(fin) = resto[inicio..].find('>') else {
            break;
        };
        if let Some(limpio) = limpiar_identificador(&resto[inicio..=(inicio + fin)]) {
            salida.push(limpio);
        }
        resto = &resto[inicio + fin + 1..];
    }
    salida
}

fn limpiar_identificador(crudo: &str) -> Option<String> {
    let limpio = crudo
        .trim()
        .trim_start_matches('<')
        .trim_end_matches('>')
        .trim();
    if limpio.is_empty() || limpio.chars().any(char::is_whitespace) {
        return None;
    }
    Some(limpio.to_owned())
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn la_raiz_es_el_primer_references() {
        let claves = Claves::desde_cabeceras(
            Some("<raiz@usc.test> <segundo@usc.test>"),
            Some("<respuesta@usc.test>"),
        );
        assert_eq!(claves.raiz(), Some("raiz@usc.test"));
        assert_eq!(claves.referencias.len(), 2);
    }

    #[test]
    fn sin_references_la_raiz_es_el_propio_message_id() {
        let claves = Claves::desde_cabeceras(None, Some("<solo@usc.test>"));
        assert_eq!(claves.raiz(), Some("solo@usc.test"));
        assert_eq!(
            de_mensaje("alumno@usc.test", &claves),
            Some(format!(
                "alumno@usc.test:{}",
                huella_corta(b"solo@usc.test")
            ))
        );
    }

    #[test]
    fn sin_nada_no_se_inventa_un_hilo() {
        let claves = Claves::desde_cabeceras(None, None);
        assert_eq!(claves.raiz(), None);
        assert_eq!(de_mensaje("alumno@usc.test", &claves), None);
    }

    #[test]
    fn dos_respuestas_del_mismo_hilo_caen_en_el_mismo_grupo() {
        let claves = vec![
            Claves::desde_cabeceras(Some("<raiz@usc.test>"), Some("<a@usc.test>")),
            Claves::desde_cabeceras(Some("<raiz@usc.test> <a@usc.test>"), Some("<b@usc.test>")),
            Claves::desde_cabeceras(None, Some("<otro@usc.test>")),
        ];
        let grupos = agrupar("alumno@usc.test", &claves);
        assert_eq!(grupos.len(), 2);
        let del_hilo = grupos
            .values()
            .find(|indices| indices.len() == 2)
            .expect("hay un hilo de dos");
        assert_eq!(del_hilo, &vec![0, 1]);
    }

    #[test]
    fn la_huella_es_estable_entre_ejecuciones() {
        let claves = Claves::desde_cabeceras(Some("<raiz@usc.test>"), None);
        let primera = de_mensaje("alumno@usc.test", &claves);
        let segunda = de_mensaje("alumno@usc.test", &claves);
        assert_eq!(primera, segunda);
        // Y cambia con la cuenta: dos cuentas no comparten hilo ni con la misma raíz.
        assert_ne!(primera, de_mensaje("otra@usc.test", &claves));
    }
}
