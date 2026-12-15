//! El vigilante de la generación: la sesión se comprueba antes y después de cada petición.
//!
//! [`crate::fuente::FuenteDelGestor`] comprueba la generación **al entregar** la credencial: si la
//! sesión cambió mientras se leía, no hay credencial y la petición ni sale. Eso es el «antes».
//! Falta el «después»: entre que la credencial sale y la respuesta vuelve, alguien puede cerrar la
//! sesión desde otra ventana, renovarla o cambiar de cuenta. La respuesta que llega entonces es de
//! una sesión que ya no existe y, servida tal cual, se mezclaría con la nueva: dos identidades en el
//! mismo proceso y ningún sitio donde eso se note, porque el transporte HTTP no cachea la identidad
//! pero la respuesta ya viene con la de antes.
//!
//! Este transporte envuelve a otro y cierra ese hueco:
//!
//! 1. captura la generación con la que empieza la petición ([`Generaciones::actual`]);
//! 2. deja hablar al transporte de dentro, que es el que hace la red;
//! 3. vuelve a mirar la generación y, si cambió, **descarta la respuesta** con
//!    [`TransporteError::GeneracionCambiada`] en vez de devolverla.
//!
//! La comparación es la de [`Generaciones::cambio_desde`], que compara contador, `nonce` y contador
//! local: una sesión cerrada en otro proceso cambia el archivo, así que también se nota desde aquí.
//!
//! Lo que **no** hace, a propósito: no cachea la identidad (cada `identidad()` pregunta a quien
//! envuelve), no reintenta y no decide si la sesión vale —eso es de la fuente y del gestor—. Solo
//! impide que una respuesta de una sesión muerta se use como si fuera de la viva.

use std::sync::Arc;

use serde_json::Value;

use crate::generacion::{Generacion, Generaciones};
use crate::{Identidad, MetodoAcceso, TransporteCampus, TransporteError};

/// Un transporte que descarta la respuesta cuando la sesión cambió mientras volaba.
pub struct TransporteVigilado {
    interior: Arc<dyn TransporteCampus>,
    generaciones: Arc<Generaciones>,
}

impl std::fmt::Debug for TransporteVigilado {
    fn fmt(&self, formateador: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formateador
            .debug_struct("TransporteVigilado")
            .field("generaciones", &self.generaciones.ruta())
            .finish_non_exhaustive()
    }
}

impl TransporteVigilado {
    /// El transporte de dentro, vigilado por la generación que se le diga.
    #[must_use]
    pub fn nuevo(interior: Arc<dyn TransporteCampus>, generaciones: Arc<Generaciones>) -> Self {
        Self {
            interior,
            generaciones,
        }
    }

    /// La generación con la que empieza una petición ahora mismo.
    ///
    /// Se expone porque una herramienta que hace **dos** llamadas seguidas necesita capturarla una
    /// vez y comprobarla al final: entre la primera y la segunda no puede colarse otra sesión.
    #[must_use]
    pub fn capturar(&self) -> Generacion {
        self.generaciones.actual()
    }

    /// La generación de dentro, para quien necesite el motivo o la época.
    #[must_use]
    pub fn generaciones(&self) -> &Arc<Generaciones> {
        &self.generaciones
    }

    /// Falla si la sesión de ahora no es la que empezó la petición.
    fn comprobar(&self, capturada: &Generacion) -> Result<(), TransporteError> {
        if self.generaciones.cambio_desde(capturada) {
            return Err(TransporteError::GeneracionCambiada);
        }
        Ok(())
    }
}

impl TransporteCampus for TransporteVigilado {
    fn identidad(&self) -> Result<Identidad, TransporteError> {
        let capturada = self.capturar();
        // Sin caché: cada llamada pregunta a quien envuelve, y así una identidad no sobrevive a la
        // sesión que la produjo.
        let identidad = self.interior.identidad()?;
        self.comprobar(&capturada)?;
        Ok(identidad)
    }

    fn invocar(&self, funcion: &str, argumentos: &Value) -> Result<Value, TransporteError> {
        let capturada = self.capturar();
        let valor = self.interior.invocar(funcion, argumentos)?;
        self.comprobar(&capturada)?;
        Ok(valor)
    }

    fn metodo(&self) -> MetodoAcceso {
        self.interior.metodo()
    }

    fn estado(&self, refrescar: bool) -> Result<Value, TransporteError> {
        let capturada = self.capturar();
        let estado = self.interior.estado(refrescar)?;
        self.comprobar(&capturada)?;
        Ok(estado)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU32, Ordering};

    use serde_json::json;

    use super::*;

    static CONTADOR: AtomicU32 = AtomicU32::new(0);

    /// Un archivo de generación propio de cada prueba: el nombre lleva proceso y contador.
    fn generaciones() -> Arc<Generaciones> {
        let unico = CONTADOR.fetch_add(1, Ordering::Relaxed);
        Arc::new(Generaciones::en(std::env::temp_dir().join(format!(
            "campus-auth-vigia-{}-{unico}.json",
            std::process::id()
        ))))
    }

    /// Un transporte de mentira que, si se le dice, cierra la sesión mientras contesta.
    struct Mentiroso {
        generaciones: Arc<Generaciones>,
        cierra_al_contestar: bool,
        invocaciones: Mutex<Vec<String>>,
        identidades: Mutex<u32>,
    }

    impl Mentiroso {
        fn nuevo(generaciones: Arc<Generaciones>, cierra_al_contestar: bool) -> Self {
            Self {
                generaciones,
                cierra_al_contestar,
                invocaciones: Mutex::new(Vec::new()),
                identidades: Mutex::new(0),
            }
        }

        fn invocaciones(&self) -> Vec<String> {
            self.invocaciones.lock().expect("sin envenenar").clone()
        }

        fn identidades(&self) -> u32 {
            *self.identidades.lock().expect("sin envenenar")
        }
    }

    impl TransporteCampus for Mentiroso {
        fn identidad(&self) -> Result<Identidad, TransporteError> {
            *self.identidades.lock().expect("sin envenenar") += 1;
            if self.cierra_al_contestar {
                self.generaciones.nueva_generacion("prueba");
            }
            Ok(Identidad { user_id: 4242 })
        }

        fn invocar(&self, funcion: &str, _argumentos: &Value) -> Result<Value, TransporteError> {
            self.invocaciones
                .lock()
                .expect("sin envenenar")
                .push(funcion.to_owned());
            if self.cierra_al_contestar {
                self.generaciones.nueva_generacion("prueba");
            }
            Ok(json!({ "ok": true }))
        }
    }

    fn vigilado(
        mentiroso: &Arc<Mentiroso>,
        generaciones: &Arc<Generaciones>,
    ) -> TransporteVigilado {
        TransporteVigilado::nuevo(
            Arc::clone(mentiroso) as Arc<dyn TransporteCampus>,
            Arc::clone(generaciones),
        )
    }

    #[test]
    fn la_respuesta_de_una_sesion_que_no_cambio_se_sirve() {
        let generaciones = generaciones();
        let mentiroso = Arc::new(Mentiroso::nuevo(Arc::clone(&generaciones), false));
        let transporte = vigilado(&mentiroso, &generaciones);
        assert_eq!(
            transporte
                .invocar("core_course_get_contents", &json!({ "courseid": 91001 }))
                .expect("la sesión sigue"),
            json!({ "ok": true })
        );
        assert_eq!(
            mentiroso.invocaciones(),
            vec!["core_course_get_contents".to_owned()]
        );
    }

    #[test]
    fn la_respuesta_de_una_sesion_cerrada_a_mitad_se_descarta() {
        let generaciones = generaciones();
        let mentiroso = Arc::new(Mentiroso::nuevo(Arc::clone(&generaciones), true));
        let transporte = vigilado(&mentiroso, &generaciones);
        let error = transporte
            .invocar("core_course_get_contents", &json!({ "courseid": 91001 }))
            .expect_err("la sesión cambió: la respuesta no vale");
        assert_eq!(error, TransporteError::GeneracionCambiada);
        // Y el mensaje no lleva ningún valor de la respuesta.
        assert!(!error.to_string().contains("ok"));
    }

    #[test]
    fn la_identidad_no_se_cachea_entre_llamadas() {
        let generaciones = generaciones();
        let mentiroso = Arc::new(Mentiroso::nuevo(Arc::clone(&generaciones), false));
        let transporte = vigilado(&mentiroso, &generaciones);
        for _ in 0..3 {
            transporte.identidad().expect("hay identidad");
        }
        assert_eq!(
            mentiroso.identidades(),
            3,
            "cada identidad tiene que preguntarse, no recordarse"
        );
    }

    #[test]
    fn una_identidad_de_una_sesion_cerrada_a_mitad_se_descarta() {
        let generaciones = generaciones();
        let mentiroso = Arc::new(Mentiroso::nuevo(Arc::clone(&generaciones), true));
        let transporte = vigilado(&mentiroso, &generaciones);
        assert_eq!(
            transporte.identidad().expect_err("la sesión cambió"),
            TransporteError::GeneracionCambiada
        );
    }
}
