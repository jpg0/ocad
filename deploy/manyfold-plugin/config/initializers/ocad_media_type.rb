Rails.application.config.to_prepare do
  if defined?(MediaType)
    MediaType.register(
      "text/x-ocad",
      :ocad,
      additional_extensions: ["ml"],
      category: :model
    )
  end
end
