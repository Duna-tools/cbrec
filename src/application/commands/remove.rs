use crate::application::utils::normalizar_modelo;
use crate::domain::value_objects::ModelName;
use crate::infrastructure::WatchedModels;
use crate::presentation::Output;

pub(crate) fn eliminar_modelos(modelos: Vec<String>, salida: &dyn Output) -> anyhow::Result<()> {
    let modelos = modelos
        .iter()
        .map(|m| normalizar_modelo(m))
        .collect::<Result<Vec<_>, _>>()?;

    let resultado = WatchedModels::update_with_warnings(|watched| {
        let changed = remove_models(watched, &modelos, salida);
        ((), changed)
    })?;
    for warning in resultado.warnings {
        salida.advertir_config(&warning.to_string());
    }
    Ok(())
}

fn remove_models(watched: &mut WatchedModels, models: &[ModelName], output: &dyn Output) -> bool {
    let mut changed = false;

    for model in models {
        if watched.remove(model.as_str()) {
            output.modelo_eliminado(model.as_str());
            changed = true;
        } else {
            output.modelo_no_encontrado_en_lista(model.as_str());
        }
    }

    changed
}

#[cfg(test)]
mod tests;
