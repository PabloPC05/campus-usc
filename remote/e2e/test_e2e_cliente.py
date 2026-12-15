"""E2E del paquete: el cliente **oficial** del SDK contra el gateway, en proceso.

Todo lo que se ejecuta aquí sale del paquete de ejemplo: la URL del recurso, el emisor, los
endpoints de registro, autorización y token, y los scopes. El servidor se levanta con esa
configuración, así que un manifiesto que prometa algo distinto de lo que el gateway sirve no
puede pasar estas pruebas.

No hay socket, ni dominio, ni cuenta, ni datos reales: fixtures sintéticas y `127.0.0.1`
equivalente en proceso.
"""

from __future__ import annotations

import httpx

from .conftest import (
    ALFA,
    BETA,
    PROVIDER,
    SESSION_COOKIE,
    Manifiesto,
    bearer,
    call_tool,
    human_login,
    list_tools,
    query_of,
    tokens_for,
)

FORO_ALFA = {"course_id": 9101, "forum_id": 5001, "text": "Respuesta sintética de prueba"}


async def test_el_flujo_oauth_completa_con_las_urls_del_paquete(
    client: httpx.AsyncClient, manifiesto: Manifiesto
) -> None:
    tokens = await tokens_for(client, manifiesto)
    assert tokens["access_token"]
    assert tokens["token_type"].casefold() == "bearer"
    assert tokens["scope"] == "campus.lectura"


async def test_el_token_responde_por_el_par_proveedor_principal(
    client: httpx.AsyncClient, manifiesto: Manifiesto
) -> None:
    tokens = await tokens_for(client, manifiesto)
    respuesta = await call_tool(client, tokens["access_token"], "whoami")
    assert not respuesta["isError"]
    cuerpo = respuesta["content"]
    assert cuerpo["principal"] == ALFA
    assert cuerpo["provider"] == PROVIDER
    assert cuerpo["display_name"] == "Estudiante Ficticio Alfa"
    # La audiencia que el paquete declara es la que el servidor comprueba.
    assert cuerpo["audience"] == manifiesto.resource.rstrip("/")


async def test_el_catalogo_servido_es_el_del_contrato(
    client: httpx.AsyncClient, manifiesto: Manifiesto
) -> None:
    tokens = await tokens_for(client, manifiesto)
    servidas = set(await list_tools(client, tokens["access_token"]))
    # El paquete pide solo lectura: no ve ninguna herramienta de escritura, y
    # `preview_escritura` exige el scope de escritura aunque no escriba.
    de_escritura = {"preview_escritura", "escribir", "cancelar_escritura"}
    assert servidas == manifiesto.catalogo - de_escritura
    assert "aprobar" not in servidas


async def test_las_fixtures_del_principal_llegan_enteras(
    client: httpx.AsyncClient, manifiesto: Manifiesto
) -> None:
    tokens = await tokens_for(client, manifiesto)
    cursos = await call_tool(client, tokens["access_token"], "cursos")
    assert not cursos["isError"]
    identificadores = {curso["id"] for curso in cursos["content"]["courses"]}
    assert identificadores == {9101, 9102}

    contenido = await call_tool(client, tokens["access_token"], "contenido", {"course_id": 9101})
    assert not contenido["isError"]
    secciones = contenido["content"]["sections"]
    assert secciones[0]["name"] == "Tema ficticio 1"

    novedades = await call_tool(client, tokens["access_token"], "novedades")
    assert not novedades["isError"]
    eventos = novedades["content"]["events"]
    fechas = [evento["starts_at"] for evento in eventos]
    assert fechas == sorted(fechas), "las novedades tienen que venir ordenadas por fecha"


async def test_un_principal_no_ve_los_cursos_del_otro(
    client: httpx.AsyncClient, manifiesto: Manifiesto
) -> None:
    tokens = await tokens_for(client, manifiesto, subject=BETA)
    cursos = await call_tool(client, tokens["access_token"], "cursos")
    identificadores = {curso["id"] for curso in cursos["content"]["courses"]}
    assert identificadores == {9201}
    assert 9101 not in identificadores


async def test_un_resource_que_no_es_el_del_paquete_no_autoriza(
    client: httpx.AsyncClient, manifiesto: Manifiesto
) -> None:
    registrado = await client.post(
        manifiesto.autenticacion["registrationUrl"],
        json={
            "redirect_uris": ["https://cliente.example.invalid/callback"],
            "token_endpoint_auth_method": "none",
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "client_name": "Cliente con otra audiencia",
        },
    )
    assert registrado.status_code == 201, registrado.text

    from .conftest import pkce

    _, challenge = pkce()
    respuesta = await client.get(
        manifiesto.autenticacion["authorizationUrl"],
        params={
            "client_id": registrado.json()["client_id"],
            "redirect_uri": "https://cliente.example.invalid/callback",
            "response_type": "code",
            "code_challenge": challenge,
            "code_challenge_method": "S256",
            "state": "estado-1",
            "scope": "campus.lectura",
            "resource": "https://otro.example.invalid/mcp",
        },
    )
    # La negativa viaja como error de OAuth en la redirección (RFC 6749), no como un 400 seco:
    # lo que importa es que no salga un `code`.
    assert respuesta.status_code == 302, respuesta.text
    destino = query_of(respuesta.headers["location"])
    assert destino.get("error") == "invalid_request", destino
    assert "code" not in destino


# --------------------------------------------------------------------------------------------
# Escrituras: la aprobación es de una persona en el navegador, no del modelo ni del conector.
# --------------------------------------------------------------------------------------------


async def test_el_catalogo_de_escritura_solo_aparece_con_su_scope(
    writes_client: httpx.AsyncClient, manifiesto: Manifiesto
) -> None:
    tokens = await tokens_for(writes_client, manifiesto, scope="campus.lectura campus.escritura")
    servidas = set(await list_tools(writes_client, tokens["access_token"]))
    assert {"escribir", "cancelar_escritura", "preview_escritura"} <= servidas
    assert servidas == set(manifiesto.catalogo)
    assert "aprobar" not in servidas


async def test_la_superficie_humana_rechaza_el_token_del_conector(
    writes_client: httpx.AsyncClient, manifiesto: Manifiesto
) -> None:
    tokens = await tokens_for(writes_client, manifiesto, scope="campus.lectura campus.escritura")
    for ruta in ("/humano/aprobar", "/humano/entrar"):
        respuesta = await writes_client.get(ruta, headers=bearer(tokens["access_token"]))
        assert respuesta.status_code == 400, (ruta, respuesta.status_code)


async def test_escribir_sin_aprobacion_no_aplica_nada(
    writes_client: httpx.AsyncClient, manifiesto: Manifiesto
) -> None:
    tokens = await tokens_for(writes_client, manifiesto, scope="campus.lectura campus.escritura")
    vista = await call_tool(
        writes_client,
        tokens["access_token"],
        "preview_escritura",
        {"action": "foro.responder", "payload": FORO_ALFA},
    )
    assert not vista["isError"]
    assert vista["content"]["requires_human_approval"] is True

    # Con el ticket pero sin que nadie haya aprobado, la escritura no se aplica.
    intento = await call_tool(
        writes_client,
        tokens["access_token"],
        "escribir",
        {
            "action": "foro.responder",
            "payload": FORO_ALFA,
            "confirmation_token": vista["content"]["confirmation_token"],
            "idempotency_key": "clave-sin-aprobacion",
        },
    )
    assert intento["isError"]
    assert intento["content"]["code"] in {"approval_required", "confirmation_invalid"}


async def test_la_aprobacion_en_el_navegador_es_lo_que_aplica(
    writes_client: httpx.AsyncClient, manifiesto: Manifiesto
) -> None:
    """El recorrido completo: vista previa, persona que aprueba, escritura aplicada."""

    token = (await tokens_for(writes_client, manifiesto, scope="campus.lectura campus.escritura"))[
        "access_token"
    ]
    vista = await call_tool(
        writes_client,
        token,
        "preview_escritura",
        {"action": "foro.responder", "payload": FORO_ALFA},
    )
    assert not vista["isError"]
    preview = vista["content"]
    assert preview["resource"] == "course:9101/forum:5001"
    assert preview["resource_version"] == 3

    csrf = await human_login(writes_client, ALFA)
    # La cookie de la persona no sirve para llamar a /mcp: son dos credenciales distintas.
    assert writes_client.cookies.get(SESSION_COOKIE)
    decision = await writes_client.post(
        "/humano/aprobar",
        data={
            "csrf": csrf,
            "ticket_id": preview["preview_id"],
            "summary_digest": preview["summary_digest"],
            "decision": "aprobar",
        },
    )
    assert decision.status_code in {200, 303}, decision.text

    aplicada = await call_tool(
        writes_client,
        token,
        "escribir",
        {
            "action": "foro.responder",
            "payload": FORO_ALFA,
            "confirmation_token": preview["confirmation_token"],
            "idempotency_key": "clave-aprobada-1",
        },
    )
    assert not aplicada["isError"], aplicada
    cuerpo = aplicada["content"]
    assert cuerpo["applied"] is True
    assert cuerpo["resource"] == "course:9101/forum:5001"
    # Exactamente una versión más: ni la misma (no escribió) ni dos (se pasó).
    assert cuerpo["resource_version"] == 4


async def test_la_cookie_de_persona_no_abre_el_mcp(
    writes_client: httpx.AsyncClient, manifiesto: Manifiesto
) -> None:
    await human_login(writes_client, ALFA)
    respuesta = await writes_client.post("/mcp", json={}, headers={"Accept": "application/json"})
    assert respuesta.status_code in {400, 401, 403}, respuesta.status_code
