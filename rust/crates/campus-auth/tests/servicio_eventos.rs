//! Una lista de cursos vacía significa «sin filtro», como en el oráculo.
//!
//! El oráculo escribe `wanted = set(course_ids or [])`: en Python una lista vacía es falsy, así que
//! `course_ids=[]` **no filtra**. La primera versión del port convertía `Some(&[])` en un conjunto
//! vacío y el `retain` se llevaba todos los eventos: devolvía cero donde el oráculo devuelve la
//! lista entera. Esta prueba fija la equivalencia para que no vuelva, porque el fallo no se veía
//! desde ninguna herramienta registrada hasta que una lectura empezó a pasar la lista tal cual.

use std::sync::atomic::{AtomicUsize, Ordering};

use campus_auth::servicio::listar_eventos;
use campus_auth::{Identidad, MetodoAcceso, TransporteCampus, TransporteError};
use serde_json::{Value, json};

/// El Campus de mentira: un solo evento accionable a nombre de la cuenta.
struct UnEvento {
    paginas: AtomicUsize,
}

impl UnEvento {
    fn nuevo() -> Self {
        Self {
            paginas: AtomicUsize::new(0),
        }
    }
}

impl TransporteCampus for UnEvento {
    fn identidad(&self) -> Result<Identidad, TransporteError> {
        Ok(Identidad { user_id: 4242 })
    }

    fn invocar(&self, funcion: &str, argumentos: &Value) -> Result<Value, TransporteError> {
        if funcion != "core_calendar_get_action_events_by_timesort" {
            return Err(TransporteError::FuncionNoDisponible {
                funcion: funcion.to_owned(),
            });
        }
        // La primera página trae el evento; la segunda, para que el paginador pare, vacía. El
        // paginador pide por `aftereventid`, así que se respeta.
        let despues = argumentos
            .get("aftereventid")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        self.paginas.fetch_add(1, Ordering::SeqCst);
        if despues > 0 {
            return Ok(json!({"events": []}));
        }
        Ok(json!({"events": [{
            "id": 21,
            "name": "Hoja 3 pendiente",
            "description": "Entrega",
            "eventtype": "due",
            "modulename": "assign",
            "courseid": 9,
            "course": {"id": 9, "fullname": "Cálculo I", "fullnamedisplay": "Cálculo I"},
            "timestart": 1_769_000_000,
            "timesort": 1_769_000_000,
            "timeduration": 0,
            "url": "https://campus.example/mod/assign/view.php?id=44",
            "action": {"name": "Entregar", "url": "https://campus.example/mod/assign/view.php?id=44", "actionable": true, "itemcount": 0}
        }]}))
    }

    fn metodo(&self) -> MetodoAcceso {
        MetodoAcceso::WebserviceRest
    }
}

#[test]
fn una_lista_de_cursos_vacia_no_filtra_nada() {
    let transporte = UnEvento::nuevo();
    let sin_filtro = listar_eventos(&transporte, 1_768_471_200, 60, false, None, 50)
        .expect("la lectura sin filtro funciona");
    let lista_vacia = listar_eventos(&transporte, 1_768_471_200, 60, false, Some(&[]), 50)
        .expect("la lista vacía es «sin filtro», no un error");
    assert!(
        !sin_filtro.is_empty(),
        "el fixture tiene que devolver al menos un evento"
    );
    assert_eq!(
        lista_vacia, sin_filtro,
        "Some(&[]) y None tienen que dar lo mismo, como `course_ids or []` en el oráculo"
    );
}

#[test]
fn una_lista_con_cursos_si_filtra() {
    let transporte = UnEvento::nuevo();
    let ajeno = listar_eventos(&transporte, 1_768_471_200, 60, false, Some(&[7]), 50)
        .expect("la lectura con filtro funciona");
    assert!(
        ajeno.is_empty(),
        "el evento es del curso 9 y se pidió el 7: no puede salir"
    );
    let propio = listar_eventos(&transporte, 1_768_471_200, 60, false, Some(&[9]), 50)
        .expect("la lectura con filtro funciona");
    assert_eq!(propio.len(), 1);
}
