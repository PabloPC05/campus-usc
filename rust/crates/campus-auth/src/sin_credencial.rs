//! El transporte que no habla: el piloto en producción, sin credencial.
//!
//! Mientras no haya un flujo de acceso autorizado, el binario **no puede** contestar con datos de
//! mentira: un cliente que pregunte por sus cursos en producción y reciba los cursos de un Campus
//! inventado está peor que si recibe un error, porque no hay forma de distinguir lo uno de lo otro.
//!
//! Este transporte es la respuesta: implementa [`TransporteCampus`] y devuelve
//! [`TransporteError::SinSesion`] en **todas** las llamadas, con el mismo texto que el oráculo
//! cuando no hay sesión. El modo sintético no se cae a esto ni esto se cae al sintético: la elección
//! es explícita, la hace el binario con `CAMPUS_USC_RS_FIXTURES`, y `doctor` dice cuál está puesta.

use serde_json::Value;

use crate::{Identidad, TransporteCampus, TransporteError};

/// El Campus sin sesión: toda llamada falla cerrada.
#[derive(Debug, Clone, Copy, Default)]
pub struct SinCredencial;

impl SinCredencial {
    /// El transporte cerrado.
    #[must_use]
    pub const fn nuevo() -> Self {
        Self
    }
}

impl TransporteCampus for SinCredencial {
    fn identidad(&self) -> Result<Identidad, TransporteError> {
        Err(TransporteError::SinSesion)
    }

    fn invocar(&self, _funcion: &str, _argumentos: &Value) -> Result<Value, TransporteError> {
        Err(TransporteError::SinSesion)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn toda_llamada_falla_cerrada_con_el_texto_del_oraculo() {
        let transporte = SinCredencial::nuevo();
        let error = transporte
            .identidad()
            .expect_err("sin sesión no hay identidad");
        assert_eq!(error, TransporteError::SinSesion);
        let error = transporte
            .invocar(
                "core_course_get_enrolled_courses_by_timeline_classification",
                &json!({}),
            )
            .expect_err("sin sesión no se lee nada");
        assert_eq!(error, TransporteError::SinSesion);
        assert_eq!(
            error.to_string(),
            "No hay una sesión del Campus Virtual. Ejecuta `mcp-usc login`."
        );
    }

    #[test]
    fn el_estado_del_sitio_tampoco_se_inventa() {
        let transporte = SinCredencial::nuevo();
        assert_eq!(
            transporte
                .estado(false)
                .expect_err("sin sesión no hay estado"),
            TransporteError::SinSesion
        );
    }
}
