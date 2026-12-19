require "cgi"

class FileHandlers::OcadEditor < FileHandlers::Base
  ENVIRONMENTS = [:client].freeze
  INPUT_TYPES = (defined?(Mime::EXTENSION_LOOKUP) ? Mime::EXTENSION_LOOKUP.slice("ocad", "ml").values.compact : ["text/x-ocad"]).freeze

  def self.available?
    !(ENV["OCAD_WEB_URL"].nil? || ENV["OCAD_WEB_URL"].strip.empty?)
  end

  def self.open_url_for(file, client_os: nil)
    base = ENV["OCAD_WEB_URL"]
    return nil if base.nil? || base.strip.empty?

    manyfold_id =
      if file.respond_to?(:model) && file.model
        if file.model.respond_to?(:public_id) && file.model.public_id
          file.model.public_id
        elsif file.model.respond_to?(:id)
          file.model.id
        end
      elsif file.respond_to?(:model_id)
        file.model_id
      end

    filename = file.respond_to?(:filename) ? file.filename.to_s : file.to_s

    params = []
    params << "manyfold=#{CGI.escape(manyfold_id.to_s)}" if !manyfold_id.nil? && !manyfold_id.to_s.empty?
    params << "file=#{CGI.escape(filename)}" unless filename.empty?

    trimmed = base.strip.sub(%r{/+\z}, "")
    "#{trimmed}/?#{params.join("&")}"
  end
end
