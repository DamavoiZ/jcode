//! Gateway process startup wiring for the serverless runtime.

use super::*;

/// Start a `ServerlessGateway` backed by the real `Agent` loop and
/// reverse-connected `remote_exec` workers.
pub async fn start_agent_gateway(
    bind_addr: SocketAddr,
    storage_root: PathBuf,
    proxy_endpoint: String,
    signer: TenantGrantSigner,
    provider_factory: ProviderFactory,
) -> Result<ServerlessGateway> {
    let verifier = account_verifier_with_storage(Some(storage_root.clone()));
    start_gateway_with(
        bind_addr,
        storage_root,
        proxy_endpoint,
        signer,
        provider_factory,
        verifier,
        Arc::new(sandbox::Pool::default()),
    )
    .await
}

pub(super) async fn start_gateway_with(
    bind_addr: SocketAddr,
    storage_root: PathBuf,
    proxy_endpoint: String,
    signer: TenantGrantSigner,
    provider_factory: ProviderFactory,
    account_verifier: jcode_serverless::gateway::AccountVerifier,
    sandboxes: Arc<sandbox::Pool>,
) -> Result<ServerlessGateway> {
    mark_agent_gateway_process();
    let worker_attach: WorkerAttachHandler = Arc::new(
        |ctx, session_id, stream, workdir, env_name, client_env, capabilities| {
            Box::pin(async move {
                let scoped = scoped_session_id(ctx.tenant_id(), &session_id);
                // Remember, across runtime restarts, that this session's
                // workspace lives on a client device.
                remote_exec::require_session_worker(scoped.clone());
                if ctx
                    .store()
                    .write_scoped(worker_marker(&session_id), b"")
                    .is_err()
                {
                    crate::logging::warn(
                        "Cannot persist hosted worker marker, refusing attachment",
                    );
                    return;
                }
                let (read_half, write_half) = stream.into_split();
                let disconnected = remote_exec::attach_gateway_worker_stream(
                    scoped,
                    env_name,
                    client_env,
                    read_half,
                    write_half,
                    workdir.map(PathBuf::from),
                    capabilities,
                )
                .await;
                // The sender is dropped to signal EOF, not sent a value.
                if disconnected.await.is_ok() {
                    crate::logging::debug("Worker explicitly signaled disconnect");
                }
            })
        },
    );

    let mobile_device = sandboxes.devices.handler();
    let swarms = Arc::new(swarm::Hub::default());
    let turn_admission = swarms.admission();
    let turn_executor: TurnExecutor = Arc::new(move |ctx, session_id, req: TurnRequest| {
        let sandboxes = sandboxes.clone();
        let swarms = swarms.clone();
        let provider_factory = Arc::clone(&provider_factory);
        Box::pin(async move {
            let scoped = ctx.execution_scope(&session_id);
            let mobile = ctx.mobile_workspace(&session_id);
            if mobile.is_none()
                && ctx
                    .store()
                    .read_optional(worker_marker(&session_id))?
                    .is_some()
            {
                remote_exec::require_session_worker(scoped.clone());
            }
            let provider = if req.provider == "worker" {
                worker_inference::WorkerInference::for_turn(&scoped, &req)?
            } else {
                provider_factory(&ctx, &req.provider)?
            };
            if req.provider != "worker"
                && let Some(route) = req
                    .context
                    .as_ref()
                    .and_then(|context| context.route.as_ref())
                    // Older clients (<=1.5.0) could default to internal Codex
                    // catalog models such as `codex-auto-review`. Serve those
                    // turns with the account's normal default model instead.
                    .filter(|route| !is_internal_codex_model(&route.model))
            {
                let selection = jcode_provider_core::RouteSelection::from_model_route(
                    &jcode_provider_core::ModelRoute {
                        model: route.model.clone(),
                        provider: req.provider.clone(),
                        api_method: route
                            .api_method
                            .clone()
                            .unwrap_or_else(|| "current".to_string()),
                        available: true,
                        detail: String::new(),
                        cheapness: None,
                        usage: None,
                    },
                );
                if route.api_method.is_some() {
                    provider.set_route_selection(&selection)?;
                } else {
                    provider.set_model(&route.model)?;
                }
            }
            if req.provider == "openai"
                && mobile.is_none()
                && let Some(context) = &req.context
            {
                provider.set_turn_quota(&context.account_quota);
            }
            provider.set_automatic_account_failover(
                req.context
                    .as_ref()
                    .is_some_and(|context| context.allow_account_failover),
            );
            provider.set_retry_recoverable_rate_limits(
                req.context
                    .as_ref()
                    .is_some_and(|c| c.retry_recoverable_rate_limits),
            );
            if let Some(effort) = req
                .context
                .as_ref()
                .and_then(|context| context.reasoning_effort.as_deref())
            {
                provider.set_reasoning_effort(effort)?;
            }
            let registry = tool_scope::for_turn(Arc::clone(&provider), &req).await?;
            // A signed workspace capability is valid only for this live turn.
            // Registration and selection restoration never provision compute.
            let _sandbox_permit = sandboxes.install(&registry, &ctx, &session_id).await?;
            let _activity =
                jcode_serverless::gateway::EnvironmentActivity::begin(&ctx, &session_id);
            if mobile.is_none() && req.context.as_ref().is_some_and(|c| c.feedback_enabled) {
                registry
                    .register(
                        "maintainer_feedback".into(),
                        Arc::new(crate::tool::feedback::MaintainerFeedbackTool::hosted(
                            ctx.store(),
                        )),
                    )
                    .await;
            }
            let mut session = Session::create_with_id(
                scoped.clone(),
                None,
                Some(format!("serverless:{session_id}")),
            );
            if let Some(state) = jcode_serverless::gateway::handoff::take_resume() {
                anyhow::ensure!(
                    remote_exec::selected_worker_usage(
                        &scoped,
                        req.context
                            .as_ref()
                            .and_then(|c| c.submitting_client_env.as_deref())
                    )
                    .await
                    .1 == Some(true),
                    "handoff requires original execution environment"
                );
                session = serde_json::from_str(
                    state
                        .as_str()
                        .ok_or_else(|| anyhow::anyhow!("invalid continuation"))?,
                )?;
                anyhow::ensure!(session.id == scoped, "continuation scope mismatch");
            } else {
                conversation::restore(&ctx, &session_id, &req, &mut session)?;
            }
            if mobile.is_some() {
                session.system_prompt = Some(sandbox::system_prompt(false));
            }
            session.use_external_store();
            // A worker is already bound to this turn's model on the client.
            // Let Agent read it rather than trying to select it (and reload
            // auth) on a gateway transport that cannot switch models.
            session.model = (req.provider != "worker").then(|| provider.model());
            session.reasoning_effort = provider.reasoning_effort();
            session.provider_key = Some(
                req.context
                    .as_ref()
                    .and_then(|context| context.route.as_ref())
                    .and_then(|route| route.api_method.clone())
                    .unwrap_or_else(|| req.provider.clone()),
            );
            session.route_api_method = req
                .context
                .as_ref()
                .and_then(|context| context.route.as_ref())
                .and_then(|route| route.api_method.clone())
                .or_else(|| {
                    provider.oauth_account_label().map(|label| {
                        format!(
                            "{}-oauth@{label}",
                            if req.provider == "anthropic" {
                                "claude"
                            } else {
                                "openai"
                            }
                        )
                    })
                });
            let served = Arc::clone(&provider);
            let submitting_env = req
                .context
                .as_ref()
                .and_then(|c| c.submitting_client_env.clone());
            // Snapshot the selected worker before the turn too: devices often
            // detach (reload, sleep, network) before the turn finishes, which
            // would otherwise drop the execution environment from telemetry.
            let started_on =
                remote_exec::selected_worker_usage(&scoped, submitting_env.as_deref()).await;
            // Registry::clone shares tools but starts fresh compaction state.
            // Use the exact registry the agent will seed, after restore/handoff.
            let agent_registry = registry.clone();
            agent_registry.bind_hosted_history(&session).await?;
            let mut agent = Agent::new_with_session(provider, agent_registry, session, None);
            if mobile.is_some() {
                agent.set_memory_enabled(false);
            }
            // Attaching the native agent restores the session's model through
            // set_model. Only now can we restore the intent behind that route.
            if req.provider == "openai" {
                let policy = match req.context.as_ref() {
                    Some(c)
                        if c.route
                            .as_ref()
                            .is_some_and(|r| !is_internal_codex_model(&r.model)) =>
                    {
                        c.allow_model_fallback
                    }
                    _ => Some(true),
                };
                served.set_automatic_model_fallback(policy);
            }
            if let Some(mode) = req.context.as_ref().and_then(|c| c.jarvis) {
                let origin = submitting_env
                    .as_deref()
                    .context("Jarvis requires a submitting client")?;
                remote_exec::register_speech(&registry, &scoped, &session_id, origin).await?;
                agent.hosted_jarvis = Some(mode);
            }
            let swarm_endpoint = swarms
                .attach(
                    &ctx,
                    &session_id,
                    &registry,
                    &served,
                    agent.soft_interrupt_queue(),
                )
                .await?;
            let (result, mut usage, served_account) = turn_usage::capture(
                &req.provider,
                &served.model(),
                crate::message::video::SUBMITTER.scope(
                    Arc::new(remote_exec::RemoteVideoReader {
                        scoped_session_id: scoped.clone(),
                        submitting_client_env: submitting_env.clone(),
                    }),
                    TURN_HUB.scope(
                        (swarms, submitting_env.clone()),
                        crate::tool::inline_html::ISSUER.scope(
                            req.context
                                .as_ref()
                                .filter(|c| c.supports_inline_html)
                                .map(|_| scoped.clone()),
                            conversation::execute(&mut agent, Some(swarm_endpoint)),
                        ),
                    ),
                ),
            )
            .await;
            let mut result: TurnResult = result?;
            if mobile.is_some()
                && let Some(context) = &mut result.context
            {
                // Rebuild trusted policy from the binary on each turn.
                context.system = None;
            }
            let finished_on =
                remote_exec::selected_worker_usage(&scoped, submitting_env.as_deref()).await;
            (usage.execution_env, usage.execution_env_local) =
                remote_exec::merge_worker_usage(started_on, finished_on);
            result.usage = Some(usage);
            // The provider shares account health with worker forks. Only the
            // coordinator's captured native attempts belong in this receipt.
            result.served_account = served_account;
            Ok(result)
        })
    });

    let admin_token = optional_env("JCODE_ADMIN_TOKEN")
        .filter(|s| !s.trim().is_empty())
        .map(jcode_serverless::SecretString::new);

    let reload_handler: Option<jcode_serverless::gateway::ReloadHandler> =
        optional_env("JCODE_RELOAD_CMD")
            .filter(|s| !s.trim().is_empty())
            .map(|cmd| -> jcode_serverless::gateway::ReloadHandler {
                Arc::new(move |req| {
                    let cmd = cmd.clone();
                    Box::pin(async move {
                        let tag = req.release_tag.unwrap_or_else(|| "latest".to_string());
                        let url = req.download_url.as_deref().unwrap_or("");
                        jcode_env::tokio_command("sh")
                            .arg("-c")
                            .arg(&cmd)
                            .env("JCODE_RELEASE_TAG", &tag)
                            .env("JCODE_RELEASE_URL", url)
                            .spawn()?;
                        Ok(format!("spawned reload command for release `{tag}`"))
                    })
                })
            });

    ServerlessGateway::start_with_handlers(
        bind_addr,
        storage_root,
        proxy_endpoint,
        signer,
        GatewayHandlers {
            mobile_models: Some(crate::serverless_client::mobile_models),
            mobile_oauth: Some(routing::mobile_oauth),
            turn_admission: Some(turn_admission),
            turn_executor: Some(turn_executor),
            worker_attach: Some(worker_attach),
            mobile_device: Some(mobile_device),
            account_verifier: Some(account_verifier),
            reload_handler,
            admin_token,
            max_turns_per_minute: None,
        },
    )
    .await
}
