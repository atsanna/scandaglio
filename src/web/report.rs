//! «Segnala un sito»: chiunque può proporre un indirizzo da indicizzare.
//! La segnalazione resta in attesa finché l'amministrazione non la approva.

use super::layout::{footer, page, simple_header};
use super::prefs::Prefs;
use super::state::AppState;
use crate::settings::{self, Settings};
use axum::extract::{Form, Query, State};
use axum::http::HeaderMap;
use axum::response::{Html, IntoResponse, Redirect, Response};
use serde::Deserialize;
use std::sync::Arc;

/// Segnalazioni pubbliche accettate al massimo in un'ora, contro gli abusi.

#[derive(Deserialize, Default)]
pub(crate) struct ReportQuery {
    esito: Option<String>,
}

pub(crate) async fn report_page(headers: HeaderMap, Query(q): Query<ReportQuery>) -> Html<String> {
    let prefs = Prefs::from_headers(&headers);
    let msg = match q.esito.as_deref() {
        Some("ok") => r#"<p class="saved" role="status">Grazie: la segnalazione è arrivata e verrà valutata.</p>"#,
        Some("gia") => r#"<p class="saved" role="status">Questo indirizzo era già stato segnalato.</p>"#,
        Some("troppe") => r#"<p class="saved" role="alert">Troppe segnalazioni in questo momento: riprova più tardi.</p>"#,
        Some("errore") => r#"<p class="saved" role="alert">Indirizzo non valido: deve cominciare con http:// o https://.</p>"#,
        _ => "",
    };
    let body = format!(
        r#"{}<div class="wrap doc"><h1>Segnala un sito</h1>{msg}
<p>Conosci un sito che dovrebbe comparire nei risultati? Segnalalo qui. Le segnalazioni vengono controllate a mano: quelle approvate sono visitate per prime al prossimo aggiornamento dell'indice.</p>
<form class="form" method="post" action="/segnala">
<label for="url">Indirizzo del sito o della pagina</label><input type="text" id="url" name="url" placeholder="https://www.esempio.it/" required maxlength="400"><span class="hint">La pagina iniziale basta: i link interni vengono seguiti.</span>
<label for="note">Perché è utile (facoltativo)</label><input type="text" id="note" name="note" maxlength="200"><span class="hint">Un cenno al contenuto aiuta chi valuta.</span>
<input type="text" name="sito_web" value="" tabindex="-1" autocomplete="off" aria-hidden="true" style="position:absolute;left:-9999px">
<div class="actions"><button class="btn primary" type="submit">Invia la segnalazione</button></div>
</form>
<p class="hint">Rispettiamo robots.txt: le pagine che i siti chiedono di non visitare restano escluse.</p></div>{}"#,
        simple_header(),
        footer()
    );
    page("Segnala un sito · Scandaglio", &prefs, &body, "")
}

#[derive(Deserialize)]
pub(crate) struct ReportForm {
    url: String,
    note: Option<String>,
    /// Campo trappola: le persone non lo vedono, i programmi automatici lo riempiono.
    sito_web: Option<String>,
}

pub(crate) async fn report_submit(State(app): State<Arc<AppState>>, Form(f): Form<ReportForm>) -> Response {
    if f.sito_web.as_deref().is_some_and(|s| !s.is_empty()) {
        return Redirect::to("/segnala?esito=ok").into_response();
    }
    let Some(u) = crate::urlnorm::parse_abs(&f.url) else {
        return Redirect::to("/segnala?esito=errore").into_response();
    };
    let note: String = f.note.unwrap_or_default().chars().take(200).collect();
    let data = app.data.clone();
    let res = tokio::task::spawn_blocking(move || -> anyhow::Result<&'static str> {
        let s = Settings::open(&data)?;
        if s.recent_public(3600)? >= crate::config::current().server.reports_per_hour {
            return Ok("troppe");
        }
        let added = s.add_suggestion(u.as_str(), note.trim(), "pubblico", settings::PENDING)?;
        Ok(if added { "ok" } else { "gia" })
    })
    .await;
    let esito = match res {
        Ok(Ok(e)) => e,
        _ => "troppe",
    };
    Redirect::to(&format!("/segnala?esito={esito}")).into_response()
}
