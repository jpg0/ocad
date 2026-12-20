class FileHandlers::Ocad < FileHandlers::Base
  ENVIRONMENTS = [:convert].freeze
  INPUT_TYPES = (defined?(Mime::EXTENSION_LOOKUP) ? Mime::EXTENSION_LOOKUP.slice("ocad", "ml").values.compact.uniq : ["text/x-ocad"]).freeze
  OUTPUT_TYPES = (defined?(Mime::EXTENSION_LOOKUP) ? Mime::EXTENSION_LOOKUP.slice("stl", "step").values.compact : ["model/stl", "model/step"]).freeze

  def self.available?
    OcadManyfold::Client.configured?
  end

  def self.infer_format(output_path, output_type)
    type_str = output_type.to_s.downcase
    return "step" if type_str.include?("step")
    return "stl" if type_str.include?("stl")

    ext = File.extname(output_path.to_s).downcase
    return "step" if ext == ".step" || ext == ".stp"
    return "stl" if ext == ".stl"

    "stl"
  end

  def self.convert(input_path, output_path, output_type: nil, deg: nil)
    source = File.read(input_path, encoding: "UTF-8")
    companions = OcadManyfold::Client.collect_step_companions(input_path, source)
    bytes = OcadManyfold::Client.export(
      source: source,
      format: infer_format(output_path, output_type),
      filename: File.basename(input_path.to_s),
      files: companions,
      deg: deg
    )
    File.binwrite(output_path, bytes)
    output_path
  end

  def convert(input_file, output_file, output_type: nil)
    self.class.convert(input_file, output_file, output_type: output_type)
  end
end
